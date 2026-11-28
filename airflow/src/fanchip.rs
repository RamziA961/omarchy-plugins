//! Writing to the motherboard's fan chip: taking a fan from the BIOS,
//! setting its speed, handing it back, and the driver's safety timer.
//!
//! On the nct6687 driver, `pwmN_enable` is 1 for a fan software drives
//! and 2 for the BIOS's own curve; `pwmN` is the speed, 0–255. The
//! `fan_control_watchdog` is a lease: while it's armed, the driver hands
//! every fan airflow took back to the BIOS by itself if airflow doesn't
//! renew it in time, which covers a daemon that hangs or is killed.
//!
//! The chip ramps a fan towards a new speed over several seconds, so a
//! `pwmN` read back right after a write shows where it is on the way,
//! not the target. Nothing here checks a write by reading `pwmN` back.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The only fan chip airflow drives. Others are read, never written.
pub const DRIVER: &str = "nct6687";
const MANUAL: &str = "1";
const BIOS: &str = "2";

/// The chip's folder under `root`, found by its driver's name.
pub fn find(root: &Path) -> Option<PathBuf> {
    std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|d| std::fs::read_to_string(d.join("name")).is_ok_and(|n| n.trim() == DRIVER))
}

/// One fan airflow may drive: its name as airflow shows it (`System fan 2`,
/// whichever name the config used) and its channel on the chip.
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub label: String,
    pub n: u32,
}

#[derive(Debug)]
pub struct FanChip {
    dir: PathBuf,
}

impl FanChip {
    pub fn at(dir: PathBuf) -> FanChip {
        FanChip { dir }
    }

    /// The chip's folder, such as `/sys/class/hwmon/hwmon10`.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Finds each fan named in `wanted` by its label on the chip, as the
    /// driver gives it or as airflow shows it. With `writing`, also checks
    /// airflow may write to it; a dry run only needs to find it. Nothing
    /// is written.
    pub fn channels(
        &self,
        wanted: &[String],
        shown: impl Fn(&str) -> String,
        writing: bool,
    ) -> Result<Vec<Channel>, String> {
        let mut found = Vec::new();
        for name in wanted {
            let hit = (1..=8).find_map(|n| {
                let raw = read(&self.dir.join(format!("fan{n}_label")))?;
                (raw == *name || shown(&raw) == *name).then(|| (n, shown(&raw)))
            });
            let Some((n, label)) = hit else {
                return Err(format!("no fan called \"{name}\" on the fan chip"));
            };
            if writing {
                for file in [format!("pwm{n}"), format!("pwm{n}_enable")] {
                    writable(&self.dir.join(&file))?;
                }
            }
            found.push(Channel { label, n });
        }
        if writing {
            writable(&self.dir.join("fan_control_watchdog"))?;
        }
        Ok(found)
    }

    /// Arms or renews the safety timer: if it isn't renewed within `secs`,
    /// the driver hands every fan airflow took back to the BIOS.
    pub fn arm(&self, secs: u32) -> io::Result<()> {
        write(&self.dir.join("fan_control_watchdog"), &secs.to_string())
    }

    pub fn disarm(&self) -> io::Result<()> {
        write(&self.dir.join("fan_control_watchdog"), "0")
    }

    /// Whether airflow (or anything) is driving this fan now. After sleep the
    /// chip can come back on the BIOS curve, which this notices.
    pub fn is_manual(&self, n: u32) -> bool {
        read(&self.dir.join(format!("pwm{n}_enable"))).as_deref() == Some(MANUAL)
    }

    /// Takes the fan from the BIOS if it isn't already, then sets its speed.
    pub fn set(&self, n: u32, pwm: u8) -> io::Result<()> {
        if !self.is_manual(n) {
            write(&self.dir.join(format!("pwm{n}_enable")), MANUAL)?;
        }
        write(&self.dir.join(format!("pwm{n}")), &pwm.to_string())
    }

    /// Hands the fan back to the BIOS, which also puts back its curve.
    pub fn release(&self, n: u32) -> io::Result<()> {
        write(&self.dir.join(format!("pwm{n}_enable")), BIOS)
    }

    /// Hands back every fan on the chip that's being driven, then turns the
    /// safety timer off. Returns how many fans it handed back. Writes
    /// nothing, and so needs no permission, when there's nothing to do.
    pub fn release_all(&self) -> io::Result<usize> {
        let mut released = 0;
        let mut first_error = None;
        for n in 1..=8 {
            if self.is_manual(n) {
                match self.release(n) {
                    Ok(()) => released += 1,
                    Err(e) => {
                        first_error.get_or_insert(e);
                    }
                }
            }
        }
        if let Some(e) = first_error {
            return Err(e);
        }
        if read(&self.dir.join("fan_control_watchdog")).is_some_and(|w| w != "0") {
            self.disarm()?;
        }
        Ok(released)
    }
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
}

/// One write, as the driver expects: the whole value at once.
fn write(path: &Path, value: &str) -> io::Result<()> {
    std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(path)?
        .write_all(value.as_bytes())
}

/// Opening for writing, without writing, tells whether a write would be
/// allowed. The usual reason it isn't: the udev rule hasn't run, or this
/// login doesn't have the airflow group yet.
pub fn writable(path: &Path) -> Result<(), String> {
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map(|_| ())
        .map_err(|e| match e.kind() {
            io::ErrorKind::PermissionDenied => format!(
                "airflow may not write {}; run bin/install, then log out and back in",
                path.display()
            ),
            _ => format!("{}: {e}", path.display()),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fan chip made of plain files, removed when dropped.
    struct FakeChip(PathBuf);

    impl FakeChip {
        fn new() -> FakeChip {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let root = std::env::temp_dir().join(format!(
                "airflow-fanchip-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let dir = root.join("hwmon10");
            std::fs::create_dir_all(&dir).unwrap();
            let files = [
                ("name", DRIVER),
                ("fan1_label", "CPU Fan"),
                ("fan4_label", "System Fan #2"),
                ("fan5_label", "System Fan #3"),
                ("fan_control_watchdog", "0"),
            ];
            for (f, v) in files {
                std::fs::write(dir.join(f), format!("{v}\n")).unwrap();
            }
            for n in 1..=8 {
                std::fs::write(dir.join(format!("pwm{n}")), "67\n").unwrap();
                std::fs::write(dir.join(format!("pwm{n}_enable")), "2\n").unwrap();
            }
            FakeChip(root)
        }

        fn dir(&self) -> PathBuf {
            self.0.join("hwmon10")
        }

        fn get(&self, f: &str) -> String {
            read(&self.dir().join(f)).unwrap()
        }
    }

    impl Drop for FakeChip {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn shown(raw: &str) -> String {
        raw.replace(" Fan", " fan").replace(" #", " ")
    }

    #[test]
    fn finds_the_chip_by_its_driver() {
        let chip = FakeChip::new();
        assert_eq!(find(&chip.0), Some(chip.dir()));
        assert_eq!(find(Path::new("/nonexistent")), None);
    }

    #[test]
    fn finds_fans_by_either_name_and_writes_nothing() {
        let chip = FakeChip::new();
        let fc = FanChip::at(chip.dir());
        let wanted = ["System fan 2".to_string(), "System Fan #3".to_string()];
        let found = fc.channels(&wanted, shown, true).unwrap();
        assert_eq!(found.iter().map(|c| c.n).collect::<Vec<_>>(), [4, 5]);
        let labels: Vec<&str> = found.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(
            labels,
            ["System fan 2", "System fan 3"],
            "the shown name, whichever was asked for"
        );
        assert_eq!(chip.get("pwm4_enable"), "2", "looking doesn't take the fan");
        let err = fc.channels(&["Pump".to_string()], shown, true).unwrap_err();
        assert!(err.contains("no fan called \"Pump\""), "{err}");
    }

    #[test]
    fn set_takes_the_fan_then_sets_its_speed() {
        let chip = FakeChip::new();
        let fc = FanChip::at(chip.dir());
        fc.set(4, 128).unwrap();
        assert_eq!(
            (chip.get("pwm4_enable").as_str(), chip.get("pwm4").as_str()),
            ("1", "128")
        );
        assert!(fc.is_manual(4));
        assert!(!fc.is_manual(5), "other fans untouched");
        assert_eq!(chip.get("pwm1_enable"), "2", "the CPU fan untouched");
    }

    #[test]
    fn notices_a_fan_the_chip_gave_back() {
        let chip = FakeChip::new();
        let fc = FanChip::at(chip.dir());
        fc.set(4, 128).unwrap();
        // As after sleep, or the safety timer running out.
        std::fs::write(chip.dir().join("pwm4_enable"), "2\n").unwrap();
        assert!(!fc.is_manual(4));
        fc.set(4, 128).unwrap();
        assert_eq!(chip.get("pwm4_enable"), "1", "taken again");
    }

    #[test]
    fn the_safety_timer() {
        let chip = FakeChip::new();
        let fc = FanChip::at(chip.dir());
        fc.arm(10).unwrap();
        assert_eq!(chip.get("fan_control_watchdog"), "10");
        fc.disarm().unwrap();
        assert_eq!(chip.get("fan_control_watchdog"), "0");
    }

    #[test]
    fn release_all_hands_back_every_driven_fan_and_stops_the_timer() {
        let chip = FakeChip::new();
        let fc = FanChip::at(chip.dir());
        fc.set(4, 128).unwrap();
        fc.set(5, 200).unwrap();
        fc.arm(10).unwrap();
        assert_eq!(fc.release_all().unwrap(), 2);
        for n in 1..=8 {
            assert_eq!(chip.get(&format!("pwm{n}_enable")), "2", "fan {n}");
        }
        assert_eq!(chip.get("fan_control_watchdog"), "0");
        assert_eq!(fc.release_all().unwrap(), 0, "nothing left to do");
    }

    #[test]
    fn release_all_with_nothing_to_do_writes_nothing() {
        let chip = FakeChip::new();
        // Read-only files: any write would fail.
        for f in std::fs::read_dir(chip.dir()).unwrap().flatten() {
            let mut perms = f.metadata().unwrap().permissions();
            perms.set_readonly(true);
            std::fs::set_permissions(f.path(), perms).unwrap();
        }
        assert_eq!(FanChip::at(chip.dir()).release_all().unwrap(), 0);
    }

    #[test]
    fn says_why_it_may_not_write() {
        let chip = FakeChip::new();
        let path = chip.dir().join("pwm4");
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms).unwrap();
        let err = FanChip::at(chip.dir())
            .channels(&["System Fan #2".to_string()], shown, true)
            .unwrap_err();
        assert!(err.contains("log out and back in"), "{err}");
        // A dry run only looks, so it finds the fan all the same.
        let found = FanChip::at(chip.dir())
            .channels(&["System Fan #2".to_string()], shown, false)
            .unwrap();
        assert_eq!(found[0].n, 4);
    }
}
