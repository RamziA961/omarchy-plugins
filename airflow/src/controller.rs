//! Drives the fans: takes `control`'s decisions to the fan chip once a
//! reading, in the mode the config asks for.
//!
//! In `on` mode, each reading it first renews the driver's safety timer,
//! then sets each fan whose speed moved by `WRITE_STEP` or more, whose
//! reason changed, or that the chip gave back (as after sleep). The chip
//! ramps fans smoothly by itself, so smaller steps add only writes. Any
//! failure lets go of every fan, says why, and waits `RETRY` before trying
//! again. Switching to `off` or `dry-run`, picking BIOS, or taking a fan
//! off the list hands those fans back at once.
//!
//! Each fan's speed is also written again every `REWRITE`, and at the
//! first reading after the machine wakes from sleep, changed or not. The
//! chip's `pwmN` reads back its ramping output rather than the target, so
//! airflow can't see a target the chip lost; writing it again puts it back.
//!
//! A dry run follows the same rules, so what it logs is what `on` would
//! write. The log gets a line when a fan's reason changes or its speed has
//! moved `LOG_STEP` since the last line, rather than one per write.

use crate::config::{Control, Mode};
use crate::control::{self, Decision, Profile, Why};
use crate::fanchip::{self, Channel, FanChip};
use crate::groups;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long the driver waits for a renewal before handing the fans back.
/// Readings come every second, so nine can be missed first.
pub const WATCHDOG_SECS: u32 = 10;
/// How long to wait after a failure before taking the fans again.
pub const RETRY: Duration = Duration::from_secs(30);
/// How often every fan's speed is written again, changed or not.
pub const REWRITE: Duration = Duration::from_secs(30);
/// The smallest change of speed worth writing, in percentage points.
pub const WRITE_STEP: f64 = 2.0;
/// How far a speed moves before the log says so again.
pub const LOG_STEP: f64 = 10.0;

/// Whether `next` is worth writing over `written`: always the first time,
/// on a new reason (such as going to full for heat), on reaching 100%,
/// and otherwise on a change of `WRITE_STEP` or more.
fn worth_writing(written: Option<&Decision>, next: &Decision) -> bool {
    match written {
        None => true,
        Some(w) => {
            w.why != next.why
                || (next.percent >= 100.0 && w.percent < 100.0)
                || (next.percent - w.percent).abs() >= WRITE_STEP
        }
    }
}

/// Whether the log should mention `next`, given the last line about it.
fn worth_logging(logged: Option<&Decision>, next: &Decision) -> bool {
    match logged {
        None => true,
        Some(l) => l.why != next.why || (next.percent - l.percent).abs() >= LOG_STEP,
    }
}

/// What airflow is doing with the fans, for the panel and `airflow sensors`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ControlState {
    pub mode: Mode,
    pub profile: Profile,
    pub fans: Vec<FanState>,
    /// Why airflow isn't driving the fans when it should be; empty when fine.
    pub problem: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FanState {
    pub label: String,
    /// The speed airflow set, or in a dry run would set; None when the
    /// BIOS has the fan.
    pub percent: Option<f64>,
    pub why: Option<Why>,
}

pub struct Controller {
    hwmon: PathBuf,
    /// The fans airflow has taken from the BIOS, and what it last wrote
    /// to each.
    held: HashMap<u32, (Channel, Decision)>,
    /// In a dry run, what each fan would have been written.
    dry: HashMap<String, Decision>,
    /// What the log last said about each fan.
    logged: HashMap<String, Decision>,
    /// The speed each fan was last decided, live or dry, which the next
    /// decision starts from.
    last: HashMap<String, f64>,
    /// The mode at the previous reading; a new one starts the log afresh.
    mode: Option<Mode>,
    /// The profile at the previous reading. Picking another one goes
    /// straight to its speeds: the slow fall is for temperatures easing
    /// off, not for someone asking for quiet.
    profile: Option<Profile>,
    /// When every fan's speed is next written again, changed or not. None
    /// writes them all at the next reading.
    rewrite_at: Option<Instant>,
    problem: String,
    retry_at: Option<Instant>,
}

impl Controller {
    pub fn new(hwmon: PathBuf) -> Controller {
        Controller {
            hwmon,
            held: HashMap::new(),
            dry: HashMap::new(),
            logged: HashMap::new(),
            last: HashMap::new(),
            mode: None,
            profile: None,
            rewrite_at: None,
            problem: String::new(),
            retry_at: None,
        }
    }

    /// One reading's worth of control.
    pub fn step(
        &mut self,
        config: &Control,
        profile: Profile,
        cpu: Option<f64>,
        gpu: Option<f64>,
    ) -> ControlState {
        let idle = |fans: &[String]| {
            fans.iter()
                .map(|label| FanState {
                    label: label.clone(),
                    percent: None,
                    why: None,
                })
                .collect::<Vec<_>>()
        };
        if self.mode != Some(config.mode) {
            self.logged.clear();
            self.mode = Some(config.mode);
        }
        if self.profile != Some(profile) {
            self.last.clear();
            self.profile = Some(profile);
        }
        let mut state = ControlState {
            mode: config.mode,
            profile,
            fans: idle(&config.fans),
            problem: String::new(),
        };
        if config.mode == Mode::Off || profile == Profile::Bios || config.fans.is_empty() {
            self.let_go();
            self.forget();
            self.problem.clear();
            self.retry_at = None;
            return state;
        }
        let live = config.mode == Mode::On;
        if live {
            self.dry.clear();
        } else {
            self.let_go();
        }
        if live && self.retry_at.is_some_and(|t| Instant::now() < t) {
            state.problem = self.problem.clone();
            return state;
        }

        let Some(dir) = fanchip::find(&self.hwmon) else {
            return self.fail(state, "the fan chip's driver isn't loaded".into());
        };
        let chip = FanChip::at(dir);
        let channels = match chip.channels(&config.fans, groups::fan_name, live) {
            Ok(c) => c,
            Err(e) => return self.fail(state, e),
        };

        let decisions: Vec<(Channel, Decision)> = channels
            .into_iter()
            .filter_map(|ch| {
                let last = self.last.get(&ch.label).copied();
                control::decide(profile, cpu, gpu, config.min, last).map(|d| (ch, d))
            })
            .collect();

        if live {
            if let Err(e) = self.drive(&chip, &decisions) {
                return self.fail(state, e);
            }
        } else {
            for (ch, d) in &decisions {
                if worth_writing(self.dry.get(&ch.label), d) {
                    self.dry.insert(ch.label.clone(), *d);
                    self.log(&ch.label, d, "dry run: would set");
                }
            }
        }
        for (ch, d) in &decisions {
            self.last.insert(ch.label.clone(), d.percent);
        }
        self.problem.clear();
        self.retry_at = None;
        // What was written (or in a dry run would have been), which can
        // trail the decision by less than WRITE_STEP.
        state.fans = decisions
            .iter()
            .map(|(ch, d)| {
                let shown = if live {
                    self.held.get(&ch.n).map(|(_, w)| *w)
                } else {
                    self.dry.get(&ch.label).copied()
                };
                let shown = shown.unwrap_or(*d);
                FanState {
                    label: ch.label.clone(),
                    percent: Some(shown.percent),
                    why: Some(shown.why),
                }
            })
            .collect();
        state
    }

    fn log(&mut self, label: &str, d: &Decision, what: &str) {
        if worth_logging(self.logged.get(label), d) {
            eprintln!("airflow: {what} {label} to {:.0}% ({:?})", d.percent, d.why);
            self.logged.insert(label.to_string(), *d);
        }
    }

    /// Drops what the next decisions would start from.
    fn forget(&mut self) {
        self.last.clear();
        self.dry.clear();
        self.logged.clear();
    }

    /// The live writes. The timer is renewed before anything else, so a
    /// fan is never driven without it.
    fn drive(&mut self, chip: &FanChip, decisions: &[(Channel, Decision)]) -> Result<(), String> {
        chip.arm(WATCHDOG_SECS)
            .map_err(|e| format!("couldn't arm the fan chip's safety timer: {e}"))?;
        // Fans no longer on the list go back to the BIOS.
        let wanted: Vec<u32> = decisions.iter().map(|(ch, _)| ch.n).collect();
        let dropped: Vec<u32> = self
            .held
            .keys()
            .copied()
            .filter(|n| !wanted.contains(n))
            .collect();
        for n in dropped {
            let _ = chip.release(n);
            self.held.remove(&n);
        }
        let rewrite = self.rewrite_at.is_none_or(|t| Instant::now() >= t);
        for (ch, d) in decisions {
            let written = self.held.get(&ch.n).map(|(_, w)| *w);
            let worth = worth_writing(written.as_ref(), d);
            let manual = chip.is_manual(ch.n);
            if !worth && manual && !rewrite {
                continue;
            }
            if written.is_some() && !manual {
                eprintln!(
                    "airflow: the fan chip gave {} back; taking it again",
                    ch.label
                );
            }
            // Written again, or taken back, without a worthwhile change:
            // write what it had.
            let d = if worth { *d } else { written.unwrap_or(*d) };
            chip.set(ch.n, control::to_pwm(d.percent))
                .map_err(|e| format!("couldn't set {}: {e}", ch.label))?;
            self.log(&ch.label, &d, "set");
            self.held.insert(ch.n, (ch.clone(), d));
        }
        if rewrite {
            self.rewrite_at = Some(Instant::now() + REWRITE);
        }
        Ok(())
    }

    /// The machine just woke from sleep, which can reset the fan chip:
    /// every fan's speed is written again at the next reading.
    pub fn woke(&mut self) {
        if !self.held.is_empty() {
            eprintln!("airflow: woke from sleep; setting the fans again");
        }
        self.rewrite_at = None;
    }

    /// Lets go of every fan, says why, and waits before trying again.
    fn fail(&mut self, mut state: ControlState, problem: String) -> ControlState {
        if problem != self.problem {
            eprintln!("airflow: not driving the fans: {problem}");
        }
        self.let_go();
        self.forget();
        self.problem = problem.clone();
        if state.mode == Mode::On {
            self.retry_at = Some(Instant::now() + RETRY);
        }
        state.problem = problem;
        state
    }

    /// Hands every fan airflow took back to the BIOS and stops the timer.
    /// Errors are only logged: the timer gives them back regardless.
    pub fn let_go(&mut self) {
        if self.held.is_empty() {
            return;
        }
        if let Some(dir) = fanchip::find(&self.hwmon) {
            let chip = FanChip::at(dir);
            for (n, (ch, _)) in &self.held {
                match chip.release(*n) {
                    Ok(()) => eprintln!("airflow: handed {} back to the BIOS", ch.label),
                    Err(e) => eprintln!("airflow: couldn't hand {} back: {e}", ch.label),
                }
            }
            if let Err(e) = chip.disarm() {
                eprintln!("airflow: couldn't stop the safety timer: {e}");
            }
        }
        self.held.clear();
        self.rewrite_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct FakeSys(PathBuf);

    impl FakeSys {
        fn new() -> FakeSys {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let root = std::env::temp_dir().join(format!(
                "airflow-controller-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let dir = root.join("hwmon10");
            std::fs::create_dir_all(&dir).unwrap();
            for (f, v) in [
                ("name", "nct6687"),
                ("fan1_label", "CPU Fan"),
                ("fan4_label", "System Fan #2"),
                ("fan5_label", "System Fan #3"),
                ("fan_control_watchdog", "0"),
            ] {
                std::fs::write(dir.join(f), format!("{v}\n")).unwrap();
            }
            for n in 1..=8 {
                std::fs::write(dir.join(format!("pwm{n}")), "67\n").unwrap();
                std::fs::write(dir.join(format!("pwm{n}_enable")), "2\n").unwrap();
            }
            FakeSys(root)
        }

        fn get(&self, f: &str) -> String {
            std::fs::read_to_string(self.0.join("hwmon10").join(f))
                .unwrap()
                .trim()
                .to_string()
        }

        fn put(&self, f: &str, v: &str) {
            std::fs::write(self.0.join("hwmon10").join(f), v).unwrap();
        }
    }

    impl Drop for FakeSys {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn config(mode: Mode) -> Control {
        Control {
            mode,
            fans: vec!["System fan 2".into(), "System fan 3".into()],
            min: 25.0,
        }
    }

    #[test]
    fn off_and_bios_write_nothing() {
        let sys = FakeSys::new();
        let mut c = Controller::new(sys.0.clone());
        for (mode, profile) in [(Mode::Off, Profile::Quiet), (Mode::On, Profile::Bios)] {
            let s = c.step(&config(mode), profile, Some(70.0), None);
            assert!(
                s.fans.iter().all(|f| f.percent.is_none()),
                "{mode:?} {profile:?}"
            );
        }
        assert_eq!(sys.get("pwm4_enable"), "2");
        assert_eq!(sys.get("fan_control_watchdog"), "0");
    }

    #[test]
    fn a_dry_run_decides_and_writes_nothing() {
        let sys = FakeSys::new();
        let mut c = Controller::new(sys.0.clone());
        let s = c.step(&config(Mode::DryRun), Profile::Balanced, Some(65.0), None);
        assert_eq!(s.fans[0].percent, Some(55.0));
        assert_eq!(s.problem, "");
        for f in ["pwm4_enable", "pwm5_enable", "pwm4", "fan_control_watchdog"] {
            let before = if f == "pwm4" {
                "67"
            } else if f.ends_with("watchdog") {
                "0"
            } else {
                "2"
            };
            assert_eq!(sys.get(f), before, "{f}");
        }
    }

    #[test]
    fn on_arms_the_timer_and_sets_only_the_listed_fans() {
        let sys = FakeSys::new();
        let mut c = Controller::new(sys.0.clone());
        let s = c.step(&config(Mode::On), Profile::Balanced, Some(65.0), None);
        assert_eq!(s.problem, "");
        assert_eq!(sys.get("fan_control_watchdog"), WATCHDOG_SECS.to_string());
        assert_eq!(
            (sys.get("pwm4_enable").as_str(), sys.get("pwm4").as_str()),
            ("1", "141")
        );
        assert_eq!(sys.get("pwm5_enable"), "1");
        assert_eq!(sys.get("pwm1_enable"), "2", "the CPU fan isn't listed");
    }

    #[test]
    fn takes_a_fan_again_when_the_chip_gives_it_back() {
        let sys = FakeSys::new();
        let mut c = Controller::new(sys.0.clone());
        c.step(&config(Mode::On), Profile::Balanced, Some(65.0), None);
        sys.put("pwm4_enable", "2\n");
        c.step(&config(Mode::On), Profile::Balanced, Some(65.0), None);
        assert_eq!(sys.get("pwm4_enable"), "1");
    }

    #[test]
    fn hands_back_on_bios_off_or_leaving_the_list() {
        let sys = FakeSys::new();
        let mut c = Controller::new(sys.0.clone());
        c.step(&config(Mode::On), Profile::Balanced, Some(65.0), None);
        let mut one = config(Mode::On);
        one.fans.pop();
        c.step(&one, Profile::Balanced, Some(65.0), None);
        assert_eq!(
            (
                sys.get("pwm4_enable").as_str(),
                sys.get("pwm5_enable").as_str()
            ),
            ("1", "2")
        );
        c.step(&one, Profile::Bios, Some(65.0), None);
        assert_eq!(sys.get("pwm4_enable"), "2");
        assert_eq!(sys.get("fan_control_watchdog"), "0");
        c.step(&config(Mode::On), Profile::Quiet, Some(65.0), None);
        c.step(&config(Mode::DryRun), Profile::Quiet, Some(65.0), None);
        assert_eq!(sys.get("pwm4_enable"), "2", "a dry run lets go");
    }

    #[test]
    fn no_cpu_reading_drives_the_fans_at_full() {
        let sys = FakeSys::new();
        let mut c = Controller::new(sys.0.clone());
        let s = c.step(&config(Mode::On), Profile::Quiet, None, None);
        assert_eq!(s.fans[0].why, Some(Why::NoCpu));
        assert_eq!(sys.get("pwm4"), "255");
    }

    #[test]
    fn a_failure_lets_go_says_why_and_waits() {
        let sys = FakeSys::new();
        let mut c = Controller::new(sys.0.clone());
        c.step(&config(Mode::On), Profile::Balanced, Some(65.0), None);
        let mut bad = config(Mode::On);
        bad.fans.push("Pump".into());
        let s = c.step(&bad, Profile::Balanced, Some(65.0), None);
        assert!(s.problem.contains("Pump"), "{}", s.problem);
        assert_eq!(sys.get("pwm4_enable"), "2", "let go");
        assert_eq!(sys.get("fan_control_watchdog"), "0");
        // Fixed, but within RETRY it waits rather than taking them again.
        let s = c.step(&config(Mode::On), Profile::Balanced, Some(65.0), None);
        assert!(!s.problem.is_empty());
        assert_eq!(sys.get("pwm4_enable"), "2");
    }

    #[test]
    fn a_missing_chip_is_a_problem_not_a_crash() {
        let mut c = Controller::new(PathBuf::from("/nonexistent/hwmon"));
        let s = c.step(&config(Mode::On), Profile::Balanced, Some(65.0), None);
        assert!(s.problem.contains("driver"), "{}", s.problem);
    }

    fn d(percent: f64, why: Why) -> Decision {
        Decision { percent, why }
    }

    #[test]
    fn writes_only_worthwhile_changes() {
        let w = d(50.0, Why::Curve);
        assert!(worth_writing(None, &w), "the first time");
        assert!(!worth_writing(Some(&w), &d(51.0, Why::Curve)));
        assert!(!worth_writing(Some(&w), &d(48.5, Why::Curve)));
        assert!(worth_writing(Some(&w), &d(52.0, Why::Curve)));
        assert!(worth_writing(Some(&w), &d(48.0, Why::Curve)));
        assert!(
            worth_writing(Some(&d(99.0, Why::Curve)), &d(100.0, Why::Curve)),
            "full is written"
        );
        assert!(
            worth_writing(Some(&d(100.0, Why::Curve)), &d(100.0, Why::TooHot)),
            "a new reason is written"
        );
    }

    #[test]
    fn logs_only_big_moves_and_new_reasons() {
        let l = d(30.0, Why::Curve);
        assert!(worth_logging(None, &l));
        assert!(!worth_logging(Some(&l), &d(39.0, Why::Curve)));
        assert!(worth_logging(Some(&l), &d(40.0, Why::Curve)));
        assert!(worth_logging(Some(&l), &d(30.0, Why::NoCpu)));
    }

    #[test]
    fn a_small_change_isnt_written_but_a_big_one_is() {
        let sys = FakeSys::new();
        let mut c = Controller::new(sys.0.clone());
        c.step(&config(Mode::On), Profile::Balanced, Some(65.0), None);
        assert_eq!(sys.get("pwm4"), "141", "55%");
        // 65.5°C wants 56%: less than WRITE_STEP away.
        let s = c.step(&config(Mode::On), Profile::Balanced, Some(65.5), None);
        assert_eq!(sys.get("pwm4"), "141");
        assert_eq!(
            s.fans[0].percent,
            Some(55.0),
            "the state shows what was written"
        );
        // 67°C wants 59%.
        c.step(&config(Mode::On), Profile::Balanced, Some(67.0), None);
        assert_eq!(sys.get("pwm4"), "151");
    }

    #[test]
    fn a_fan_taken_back_gets_what_it_had() {
        let sys = FakeSys::new();
        let mut c = Controller::new(sys.0.clone());
        c.step(&config(Mode::On), Profile::Balanced, Some(65.0), None);
        sys.put("pwm4_enable", "2\n");
        sys.put("pwm4", "67\n");
        c.step(&config(Mode::On), Profile::Balanced, Some(65.5), None);
        assert_eq!(
            (sys.get("pwm4_enable").as_str(), sys.get("pwm4").as_str()),
            ("1", "141")
        );
    }

    /// Overwrites the fake chip's speed, as a chip that lost its target
    /// would show it, then takes one more reading at the same temperature.
    fn lose_target_then_step(sys: &FakeSys, c: &mut Controller) {
        sys.put("pwm4", "0\n");
        c.step(&config(Mode::On), Profile::Balanced, Some(65.0), None);
    }

    #[test]
    fn writes_every_speed_again_after_rewrite() {
        let sys = FakeSys::new();
        let mut c = Controller::new(sys.0.clone());
        c.step(&config(Mode::On), Profile::Balanced, Some(65.0), None);
        lose_target_then_step(&sys, &mut c);
        assert_eq!(
            sys.get("pwm4"),
            "0",
            "within REWRITE, an unchanged speed isn't written"
        );
        c.rewrite_at = Some(Instant::now() - Duration::from_secs(1));
        lose_target_then_step(&sys, &mut c);
        assert_eq!(sys.get("pwm4"), "141", "written again once REWRITE is up");
        assert!(
            c.rewrite_at.is_some_and(|t| t > Instant::now()),
            "and the next one is set"
        );
    }

    #[test]
    fn writes_every_speed_again_after_waking() {
        let sys = FakeSys::new();
        let mut c = Controller::new(sys.0.clone());
        c.step(&config(Mode::On), Profile::Balanced, Some(65.0), None);
        c.woke();
        lose_target_then_step(&sys, &mut c);
        assert_eq!(sys.get("pwm4"), "141");
        assert_eq!(sys.get("pwm5"), "141");
    }

    #[test]
    fn a_new_profile_goes_straight_to_its_speed() {
        let sys = FakeSys::new();
        let mut c = Controller::new(sys.0.clone());
        c.step(&config(Mode::On), Profile::Full, Some(40.0), None);
        assert_eq!(sys.get("pwm4"), "255");
        let s = c.step(&config(Mode::On), Profile::Balanced, Some(40.0), None);
        assert_eq!(
            s.fans[0].percent,
            Some(30.0),
            "not 99%, a step down from full"
        );
        assert_eq!(sys.get("pwm4"), control::to_pwm(30.0).to_string());
    }

    #[test]
    fn slows_down_from_where_it_was() {
        let sys = FakeSys::new();
        let mut c = Controller::new(sys.0.clone());
        c.step(&config(Mode::On), Profile::Balanced, Some(75.0), None);
        // Decided 74%, a step down rather than straight to the curve, but
        // that's less than WRITE_STEP: the fan keeps 75%.
        let s = c.step(&config(Mode::On), Profile::Balanced, Some(60.0), None);
        assert_eq!(s.fans[0].percent, Some(75.0));
        // The next step, 73%, is written.
        let s = c.step(&config(Mode::On), Profile::Balanced, Some(60.0), None);
        assert_eq!(s.fans[0].percent, Some(73.0));
        assert_eq!(sys.get("pwm4"), control::to_pwm(73.0).to_string());
    }
}
