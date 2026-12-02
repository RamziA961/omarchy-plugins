//! How busy the CPU is, from `/proc/stat`, and the load average from
//! `/proc/loadavg`.
//!
//! `/proc/stat` counts the time each CPU has spent busy and idle since boot,
//! in jiffies. A percentage needs two readings: the share of the time
//! between them that was busy.

use serde::{Deserialize, Serialize};

/// Busy and total time for one line of `/proc/stat`, in jiffies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Times {
    pub busy: u64,
    pub total: u64,
}

impl Times {
    /// From one line's numbers: user nice system idle iowait irq softirq
    /// steal. Waiting on a disk is idle time, as `top` counts it. Guest time
    /// is already in user, so the fields after steal are left out.
    fn of(fields: &[u64]) -> Times {
        let total: u64 = fields.iter().take(8).sum();
        let idle = fields.get(3).copied().unwrap_or(0) + fields.get(4).copied().unwrap_or(0);
        Times {
            busy: total.saturating_sub(idle),
            total,
        }
    }

    /// The busy share, in percent, of the time from `before` to `self`.
    /// None when no time passed or the counters went backwards.
    pub fn percent_since(self, before: Times) -> Option<f64> {
        let total = self.total.checked_sub(before.total)?;
        let busy = self.busy.checked_sub(before.busy)?;
        (total > 0).then(|| (busy as f64 * 100.0 / total as f64).clamp(0.0, 100.0))
    }
}

/// One reading of `/proc/stat`: the whole CPU, then each core (each
/// hardware thread, as the kernel counts them) in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub all: Times,
    pub cores: Vec<Times>,
}

impl Snapshot {
    pub fn parse(text: &str) -> Option<Snapshot> {
        let mut all = None;
        let mut cores = Vec::new();
        for line in text.lines() {
            let mut words = line.split_whitespace();
            let Some(name) = words.next() else { continue };
            if !name.starts_with("cpu") {
                continue;
            }
            let fields: Vec<u64> = words.filter_map(|w| w.parse().ok()).collect();
            if name == "cpu" {
                all = Some(Times::of(&fields));
            } else {
                cores.push(Times::of(&fields));
            }
        }
        Some(Snapshot { all: all?, cores })
    }

    pub fn read(path: &std::path::Path) -> Option<Snapshot> {
        Snapshot::parse(&std::fs::read_to_string(path).ok()?)
    }

    /// The whole CPU's percent and each core's, since `before`. A core
    /// that came or went (a CPU taken offline) reads 0 until the next pair.
    pub fn since(&self, before: &Snapshot) -> (Option<f64>, Vec<f64>) {
        let cores = self
            .cores
            .iter()
            .enumerate()
            .map(|(i, now)| {
                before
                    .cores
                    .get(i)
                    .and_then(|b| now.percent_since(*b))
                    .unwrap_or(0.0)
            })
            .collect();
        (self.all.percent_since(before.all), cores)
    }
}

/// The run queue averaged over 1, 5 and 15 minutes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Load {
    pub one: f64,
    pub five: f64,
    pub fifteen: f64,
}

impl Load {
    pub fn parse(text: &str) -> Option<Load> {
        let mut n = text.split_whitespace().map(|w| w.parse::<f64>().ok());
        Some(Load {
            one: n.next()??,
            five: n.next()??,
            fifteen: n.next()??,
        })
    }

    pub fn read(path: &std::path::Path) -> Option<Load> {
        Load::parse(&std::fs::read_to_string(path).ok()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &str = "\
cpu  100 0 50 800 50 0 0 0 0 0
cpu0 60 0 20 400 20 0 0 0 0 0
cpu1 40 0 30 400 30 0 0 0 0 0
intr 12345 0 0
ctxt 999
";

    #[test]
    fn reads_the_whole_cpu_and_each_core() {
        let s = Snapshot::parse(STAT).unwrap();
        // Waiting on a disk counts as idle.
        assert_eq!(
            s.all,
            Times {
                busy: 150,
                total: 1000
            }
        );
        assert_eq!(s.cores.len(), 2);
        assert_eq!(
            s.cores[0],
            Times {
                busy: 80,
                total: 500
            }
        );
        assert_eq!(Snapshot::parse("intr 1 2 3\n"), None);
    }

    #[test]
    fn percent_is_the_busy_share_between_two_readings() {
        let before = Snapshot::parse(STAT).unwrap();
        let after = Snapshot::parse(
            "cpu  250 0 100 850 50 0 0 0 0 0\ncpu0 160 0 20 420 20 0 0 0 0 0\ncpu1 90 0 80 430 30 0 0 0 0 0\n",
        )
        .unwrap();
        let (all, cores) = after.since(&before);
        // 200 busy out of 250.
        assert_eq!(all, Some(80.0));
        assert_eq!(cores.len(), 2);
        assert!((cores[0] - 100.0 * 100.0 / 120.0).abs() < 1e-9);
        assert_eq!(cores[1], 100.0 * 100.0 / 130.0);
    }

    #[test]
    fn no_time_or_counters_going_back_give_nothing() {
        let s = Snapshot::parse(STAT).unwrap();
        assert_eq!(s.since(&s).0, None);
        let reset = Times { busy: 0, total: 10 };
        assert_eq!(reset.percent_since(s.all), None);
    }

    #[test]
    fn a_core_that_appeared_reads_zero() {
        let before = Snapshot::parse("cpu 1 0 0 1 0 0 0 0\ncpu0 1 0 0 1 0 0 0 0\n").unwrap();
        let after =
            Snapshot::parse("cpu 3 0 0 3 0 0 0 0\ncpu0 2 0 0 2 0 0 0 0\ncpu1 1 0 0 1 0 0 0 0\n")
                .unwrap();
        assert_eq!(after.since(&before).1, [50.0, 0.0]);
    }

    #[test]
    fn reads_the_load_average() {
        assert_eq!(
            Load::parse("0.52 1.10 0.98 2/1234 5678\n"),
            Some(Load {
                one: 0.52,
                five: 1.10,
                fifteen: 0.98
            })
        );
        assert_eq!(Load::parse("junk"), None);
        assert_eq!(Load::parse(""), None);
    }
}
