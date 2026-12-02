//! airflow's own test helper: a fake fan chip made of plain files laid out
//! like `/sys/class/hwmon`. The throwaway folders themselves come from
//! `common`. Nothing here touches real hardware. Only built for tests.

pub use common::testing::TempDir;
use std::path::{Path, PathBuf};

/// The machine airflow was written on: an nct6687 fan chip at `hwmon10`
/// with the CPU fan on header 1 and case fans on 4 and 5, every header on
/// the BIOS at pwm 67, and the safety timer off.
pub struct FakeChip(pub TempDir);

impl FakeChip {
    pub fn new() -> FakeChip {
        let sys = TempDir::new("fanchip");
        sys.files(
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
