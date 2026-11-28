//! Fan control: what speed each fan airflow drives should run at.
//!
//! Only decisions live here, from temperatures to percentages, so every
//! rule can be tested by passing numbers. `fanchip` does the writing.
//!
//! The rules, from the strongest:
//! - No CPU reading: every fan at 100%. airflow can't see the heat, so it
//!   cools as hard as it can rather than guess.
//! - At or above `TOO_HOT` on the CPU or the GPU: every fan at 100%,
//!   whatever the profile.
//! - Otherwise the profile's curve, by the hotter of the CPU and GPU, and
//!   never below the configured minimum.
//! - Speeds rise at once (the fan chip ramps them smoothly by itself) but
//!   fall only once the temperature is `DEAD_BAND` below where they were
//!   set, and then by `FALL_PER_READING` at a time, so fans don't surge.
//!   That's for temperatures easing off; picking another profile goes
//!   straight to its speeds (see `controller`).

use serde::{Deserialize, Serialize};

/// Where every fan goes to full, on the CPU's or the GPU's own reading.
pub const TOO_HOT: f64 = 90.0;
/// How far the temperature has to drop before a fan slows down.
pub const DEAD_BAND: f64 = 3.0;
/// How much a fan slows per reading (one a second) once it may.
pub const FALL_PER_READING: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    /// The BIOS's own curves; airflow lets go of every fan.
    Bios,
    Quiet,
    Balanced,
    Performance,
    /// Every fan at 100%.
    Full,
}

impl Profile {
    /// Every profile, in the order the panel and the CLI show them.
    pub const ALL: [Profile; 5] = [
        Profile::Bios,
        Profile::Quiet,
        Profile::Balanced,
        Profile::Performance,
        Profile::Full,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Profile::Bios => "bios",
            Profile::Quiet => "quiet",
            Profile::Balanced => "balanced",
            Profile::Performance => "performance",
            Profile::Full => "full",
        }
    }

    pub fn parse(name: &str) -> Option<Profile> {
        Profile::ALL.into_iter().find(|p| p.name() == name)
    }

    /// Points of (°C, percent), by the hotter of the CPU and GPU. Below the
    /// first point a fan holds the first speed, above the last the last.
    pub fn curve(self) -> &'static [(f64, f64)] {
        match self {
            Profile::Bios => &[],
            Profile::Quiet => &[
                (45.0, 25.0),
                (60.0, 35.0),
                (70.0, 50.0),
                (80.0, 75.0),
                (88.0, 100.0),
            ],
            Profile::Balanced => &[
                (40.0, 30.0),
                (55.0, 40.0),
                (65.0, 55.0),
                (75.0, 75.0),
                (85.0, 100.0),
            ],
            Profile::Performance => &[(35.0, 40.0), (50.0, 55.0), (65.0, 75.0), (75.0, 100.0)],
            Profile::Full => &[(0.0, 100.0)],
        }
    }
}

/// The speed a curve gives at `t`, drawn straight between its points.
pub fn curve_at(points: &[(f64, f64)], t: f64) -> f64 {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return 100.0;
    };
    if t <= first.0 {
        return first.1;
    }
    if t >= last.0 {
        return last.1;
    }
    for pair in points.windows(2) {
        let ((t0, p0), (t1, p1)) = (pair[0], pair[1]);
        if t <= t1 {
            return p0 + (p1 - p0) * (t - t0) / (t1 - t0);
        }
    }
    last.1
}

/// Why a fan runs at the speed it does, for the panel and the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Why {
    /// Following the profile's curve.
    Curve,
    /// No CPU temperature to go by.
    NoCpu,
    /// At or above `TOO_HOT`.
    TooHot,
    /// The Full profile.
    Full,
}

impl Why {
    /// As the log, the panel and the CLI say it.
    pub fn word(self) -> &'static str {
        match self {
            Why::Curve => "curve",
            Why::NoCpu => "no CPU reading",
            Why::TooHot => "too hot",
            Why::Full => "full",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Decision {
    pub percent: f64,
    pub why: Why,
}

/// The speed for one fan, or None to leave it to the BIOS. `last` is what
/// it was given at the previous reading, if airflow was driving it.
pub fn decide(
    profile: Profile,
    cpu: Option<f64>,
    gpu: Option<f64>,
    min: f64,
    last: Option<f64>,
) -> Option<Decision> {
    if profile == Profile::Bios {
        return None;
    }
    let full = |why| {
        Some(Decision {
            percent: 100.0,
            why,
        })
    };
    let Some(cpu) = cpu else {
        return full(Why::NoCpu);
    };
    // A GPU that can't be read right now (asleep, say) leaves the CPU to go by.
    let hottest = cpu.max(gpu.unwrap_or(cpu));
    if hottest >= TOO_HOT {
        return full(Why::TooHot);
    }
    if profile == Profile::Full {
        return full(Why::Full);
    }
    let curve = profile.curve();
    let wanted = curve_at(curve, hottest).max(min).min(100.0);
    let percent = match last {
        Some(last) if wanted < last => {
            // Slow down only once it's DEAD_BAND cooler than the speed
            // needs, then a step at a time.
            let relaxed = curve_at(curve, hottest + DEAD_BAND).max(min);
            if relaxed >= last {
                last
            } else {
                (last - FALL_PER_READING).max(wanted)
            }
        }
        _ => wanted,
    };
    Some(Decision {
        percent,
        why: Why::Curve,
    })
}

/// A percentage as the fan chip's 0–255, rounded up so a fan never runs
/// slower than asked.
pub fn to_pwm(percent: f64) -> u8 {
    (percent.clamp(0.0, 100.0) * 255.0 / 100.0).ceil() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: f64 = 25.0;

    fn pct(d: Option<Decision>) -> f64 {
        d.unwrap().percent
    }

    #[test]
    fn bios_lets_go() {
        assert_eq!(
            decide(Profile::Bios, Some(95.0), None, MIN, Some(50.0)),
            None
        );
    }

    #[test]
    fn no_cpu_reading_runs_every_fan_at_full() {
        let d = decide(Profile::Quiet, None, Some(30.0), MIN, None).unwrap();
        assert_eq!((d.percent, d.why), (100.0, Why::NoCpu));
    }

    #[test]
    fn too_hot_overrides_the_profile_from_either_chip() {
        for (cpu, gpu) in [(90.0, None), (50.0, Some(91.0))] {
            let d = decide(Profile::Quiet, Some(cpu), gpu, MIN, None).unwrap();
            assert_eq!((d.percent, d.why), (100.0, Why::TooHot), "{cpu} {gpu:?}");
        }
        assert_eq!(
            decide(Profile::Quiet, Some(89.9), None, MIN, None)
                .unwrap()
                .why,
            Why::Curve
        );
    }

    #[test]
    fn full_is_full() {
        let d = decide(Profile::Full, Some(30.0), None, MIN, None).unwrap();
        assert_eq!((d.percent, d.why), (100.0, Why::Full));
    }

    #[test]
    fn follows_the_hotter_of_cpu_and_gpu() {
        let cpu_only = pct(decide(Profile::Balanced, Some(40.0), None, MIN, None));
        let gpu_hotter = pct(decide(Profile::Balanced, Some(40.0), Some(65.0), MIN, None));
        assert_eq!(cpu_only, 30.0);
        assert_eq!(gpu_hotter, 55.0);
    }

    #[test]
    fn never_below_the_minimum() {
        assert_eq!(
            pct(decide(Profile::Quiet, Some(30.0), None, 40.0, None)),
            40.0
        );
        assert_eq!(
            pct(decide(Profile::Quiet, Some(30.0), None, 0.0, None)),
            25.0,
            "the curve's own floor"
        );
    }

    #[test]
    fn curves_interpolate_and_hold_at_the_ends() {
        let c = Profile::Balanced.curve();
        assert_eq!(curve_at(c, 20.0), 30.0);
        assert_eq!(curve_at(c, 47.5), 35.0);
        assert_eq!(curve_at(c, 99.0), 100.0);
        // Every curve rises and stays within 0-100.
        for p in [Profile::Quiet, Profile::Balanced, Profile::Performance] {
            let c = p.curve();
            assert!(
                c.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 <= w[1].1),
                "{p:?}"
            );
            assert!(c.iter().all(|(_, s)| (0.0..=100.0).contains(s)), "{p:?}");
        }
    }

    #[test]
    fn rises_at_once() {
        assert_eq!(
            pct(decide(Profile::Balanced, Some(75.0), None, MIN, Some(30.0))),
            75.0
        );
    }

    #[test]
    fn holds_within_the_dead_band_then_falls_slowly() {
        // Set at 75% for 75°C. At 73°C the curve wants less, but 73+3 is
        // still above 75°C's speed, so it holds.
        assert_eq!(
            pct(decide(Profile::Balanced, Some(73.0), None, MIN, Some(75.0))),
            75.0
        );
        // At 60°C it may slow, but only a step at a time.
        assert_eq!(
            pct(decide(Profile::Balanced, Some(60.0), None, MIN, Some(75.0))),
            74.0
        );
        // Within the dead band of a sloped stretch it holds, even close by.
        assert_eq!(
            pct(decide(Profile::Balanced, Some(60.0), None, MIN, Some(48.0))),
            48.0
        );
        // And a step never takes it below what the curve wants: below 40°C
        // Balanced is flat at 30%.
        assert_eq!(
            pct(decide(Profile::Balanced, Some(20.0), None, MIN, Some(30.5))),
            30.0
        );
    }

    #[test]
    fn profiles_round_trip_by_name() {
        for p in Profile::ALL {
            assert_eq!(Profile::parse(p.name()), Some(p));
        }
        assert_eq!(Profile::parse("loud"), None);
    }

    #[test]
    fn percent_to_pwm_rounds_up() {
        assert_eq!(to_pwm(0.0), 0);
        assert_eq!(to_pwm(25.0), 64);
        assert_eq!(to_pwm(100.0), 255);
        assert_eq!(to_pwm(150.0), 255);
    }
}
