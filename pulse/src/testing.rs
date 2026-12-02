//! Helpers the tests share: throwaway folders laid out like `/proc` or
//! `/sys`. Nothing here reads the real machine. Only built for tests.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

/// A folder of its own under the system's temp folder, removed when
/// dropped. `tag` only makes a leftover easy to trace.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> TempDir {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "pulse-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    /// A path inside the folder; "" for the folder itself.
    pub fn path(&self, rel: &str) -> PathBuf {
        if rel.is_empty() {
            self.0.clone()
        } else {
            self.0.join(rel)
        }
    }

    /// Writes `value` and a newline, as sysfs reads back, making any
    /// folders on the way.
    pub fn put(&self, rel: &str, value: &str) {
        let path = self.path(rel);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(path, format!("{value}\n")).unwrap();
    }

    /// Writes each `(file, value)` into folder `dir`.
    pub fn files(&self, dir: &str, files: &[(&str, &str)]) {
        for (name, value) in files {
            self.put(&format!("{dir}/{name}"), value);
        }
    }

    /// A process in a fake `/proc` at `proc`: its `stat` with `jiffies`
    /// of CPU time split between user and system, and `pages` resident.
    pub fn process(&self, proc: &str, pid: u32, name: &str, jiffies: u64, pages: u64) {
        let (user, system) = (jiffies / 2, jiffies - jiffies / 2);
        self.put(
            &format!("{proc}/{pid}/stat"),
            &format!("{pid} ({name}) S 1 1 1 0 -1 4194560 100 0 0 0 {user} {system} 0 0 20 0 1 0 100 1000 {pages}"),
        );
        self.put(
            &format!("{proc}/{pid}/statm"),
            &format!("1000 {pages} 50 10 0 200 0"),
        );
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
