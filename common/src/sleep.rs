//! Noticing that the machine slept, for daemons that must act on waking:
//! airflow takes the fans back from the BIOS, halo reconnects to OpenRGB.

use std::time::Instant;

/// Time lost to the monotonic clock beyond this means the machine slept.
/// Well above a loop's longest stall, well below any real sleep.
const SLEPT: f64 = 5.0;

/// Notices sleep by comparing two clocks: `/proc/uptime` keeps counting
/// while the machine sleeps, the monotonic clock behind `Instant` doesn't.
pub struct SleepWatch {
    uptime: Option<f64>,
    at: Instant,
}

impl SleepWatch {
    pub fn new() -> SleepWatch {
        SleepWatch {
            uptime: uptime(),
            at: Instant::now(),
        }
    }

    /// Whether the machine slept since the last check.
    pub fn check(&mut self) -> bool {
        let (before, at) = (self.uptime, self.at);
        self.uptime = uptime();
        self.at = Instant::now();
        match (before, self.uptime) {
            (Some(a), Some(b)) => slept(b - a, self.at.duration_since(at).as_secs_f64()),
            _ => false,
        }
    }
}

impl Default for SleepWatch {
    fn default() -> SleepWatch {
        SleepWatch::new()
    }
}

fn uptime() -> Option<f64> {
    let text = std::fs::read_to_string("/proc/uptime").ok()?;
    text.split_whitespace().next()?.parse().ok()
}

/// Whether the clock that counts sleep ran ahead of the one that doesn't.
fn slept(with_sleep: f64, awake: f64) -> bool {
    with_sleep - awake > SLEPT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gap_between_the_clocks_means_the_machine_slept() {
        assert!(!slept(0.5, 0.5), "an ordinary loop");
        assert!(!slept(3.0, 0.5), "a short stall isn't sleep");
        assert!(slept(3600.0, 0.5), "an hour asleep");
    }

    #[test]
    fn uptime_reads_from_proc_and_no_sleep_is_seen_at_once() {
        assert!(uptime().is_some_and(|u| u > 0.0));
        assert!(!SleepWatch::new().check());
    }
}
