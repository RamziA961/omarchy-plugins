//! pulse's own test helper: a process in a fake `/proc`. The throwaway
//! folders themselves come from `common`. Only built for tests.

pub use common::testing::TempDir;

/// Writes processes into a fake `/proc`.
pub trait FakeProc {
    /// A process at `proc/<pid>`: its `stat` with `jiffies` of CPU time
    /// split between user and system, and `pages` resident.
    fn process(&self, proc: &str, pid: u32, name: &str, jiffies: u64, pages: u64);
}

impl FakeProc for TempDir {
    fn process(&self, proc: &str, pid: u32, name: &str, jiffies: u64, pages: u64) {
        let (user, system) = (jiffies / 2, jiffies - jiffies / 2);
        self.put(
            &format!("{proc}/{pid}/stat"),
            &format!(
                "{pid} ({name}) S 1 1 1 0 -1 4194560 100 0 0 0 {user} {system} 0 0 20 0 1 0 100 1000 {pages}"
            ),
        );
        self.put(
            &format!("{proc}/{pid}/statm"),
            &format!("1000 {pages} 50 10 0 200 0"),
        );
    }
}
