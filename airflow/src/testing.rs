//! Helpers the tests share: throwaway folders, and a fake fan chip made of
//! plain files laid out like `/sys/class/hwmon`. Nothing here touches real
//! hardware. Only built for tests.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// A folder of its own under the system's temp folder, removed when
/// dropped. `tag` only makes a leftover easy to trace.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> TempDir {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "airflow-{tag}-{}-{}",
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

    /// The file's value, trimmed.
    pub fn get(&self, rel: &str) -> String {
        std::fs::read_to_string(self.path(rel))
            .unwrap()
            .trim()
            .to_string()
    }

    /// Writes each `(file, value)` into folder `dir`.
    pub fn chip(&self, dir: &str, files: &[(&str, &str)]) {
        for (name, value) in files {
            self.put(&format!("{dir}/{name}"), value);
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The machine airflow was written on: an nct6687 fan chip at `hwmon10`
/// with the CPU fan on header 1 and case fans on 4 and 5, every header on
/// the BIOS at pwm 67, and the safety timer off.
pub struct FakeChip(pub TempDir);

impl FakeChip {
    pub fn new() -> FakeChip {
        let sys = TempDir::new("fanchip");
        sys.chip(
            "hwmon10",
            &[
                ("name", "nct6687"),
                ("fan1_label", "CPU Fan"),
                ("fan4_label", "System Fan #2"),
                ("fan5_label", "System Fan #3"),
                ("fan_control_watchdog", "0"),
            ],
        );
        for n in 1..=8 {
            sys.put(&format!("hwmon10/pwm{n}"), "67");
            sys.put(&format!("hwmon10/pwm{n}_enable"), "2");
        }
        FakeChip(sys)
    }

    /// What `/sys/class/hwmon` would be.
    pub fn root(&self) -> PathBuf {
        self.0.path("")
    }

    /// The chip's own folder.
    pub fn dir(&self) -> PathBuf {
        self.0.path("hwmon10")
    }

    pub fn get(&self, file: &str) -> String {
        self.0.get(&format!("hwmon10/{file}"))
    }

    pub fn put(&self, file: &str, value: &str) {
        self.0.put(&format!("hwmon10/{file}"), value);
    }

    /// Makes every file read-only, so any write fails.
    pub fn read_only(&self) {
        read_only(&self.dir());
    }
}

/// Makes every file in `dir` read-only.
pub fn read_only(dir: &Path) {
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        let mut perms = f.metadata().unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(f.path(), perms).unwrap();
    }
}
