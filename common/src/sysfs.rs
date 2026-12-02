//! Reading and writing the kernel's sysfs files: one small value per file,
//! written in one go.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// A file's value, trimmed; None when it can't be read or is empty.
pub fn read(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// A file's value as a whole number. A sensor that can't be read right now
/// (a sleeping GPU answers with an error) gives None rather than zero.
pub fn read_number(path: &Path) -> Option<i64> {
    read(path)?.parse().ok()
}

/// One write, as drivers expect: the whole value at once.
pub fn write(path: &Path, value: &str) -> io::Result<()> {
    std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(path)?
        .write_all(value.as_bytes())
}

/// Every `hwmonN` folder under `root`, hwmon10 after hwmon9 rather than
/// after hwmon1. The numbers depend on the order drivers load, so callers
/// know a chip by its `name` file, not its number.
pub fn hwmon_dirs(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort_by_key(|p| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        name.trim_start_matches("hwmon")
            .parse::<u32>()
            .unwrap_or(u32::MAX)
    });
    dirs
}

/// The folder of the first chip whose driver is called `driver`.
pub fn find_chip(root: &Path, driver: &str) -> Option<PathBuf> {
    hwmon_dirs(root)
        .into_iter()
        .find(|d| read(&d.join("name")).as_deref() == Some(driver))
}

/// The first `hwmonN` folder under `dir`, as a device's own `hwmon` folder
/// holds; a graphics card has one.
pub fn first_hwmon(dir: &Path) -> Option<PathBuf> {
    hwmon_dirs(dir).into_iter().find(|d| {
        d.file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("hwmon"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    #[test]
    fn reads_trimmed_values_and_numbers() {
        let dir = TempDir::new("sysfs");
        dir.put("a", "  42\n");
        dir.put("empty", "\n");
        dir.put("junk", "abc\n");
        assert_eq!(read(&dir.path("a")).as_deref(), Some("42"));
        assert_eq!(read(&dir.path("empty")), None);
        assert_eq!(read(&dir.path("missing")), None);
        assert_eq!(read_number(&dir.path("a")), Some(42));
        assert_eq!(read_number(&dir.path("junk")), None);
    }

    #[test]
    fn writes_the_whole_value() {
        let dir = TempDir::new("sysfs");
        dir.put("pwm1", "255\n");
        write(&dir.path("pwm1"), "7").unwrap();
        assert_eq!(dir.get("pwm1"), "7", "shorter values replace, not overlay");
        assert!(write(&dir.path("missing/pwm1"), "7").is_err());
    }

    #[test]
    fn lists_hwmon_folders_in_number_order_and_finds_by_driver() {
        let dir = TempDir::new("sysfs");
        for (n, driver) in [(10, "nct6687"), (2, "amdgpu"), (9, "nvme")] {
            dir.put(&format!("hwmon{n}/name"), driver);
        }
        let names: Vec<String> = hwmon_dirs(&dir.path(""))
            .iter()
            .map(|d| d.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["hwmon2", "hwmon9", "hwmon10"]);
        assert_eq!(
            find_chip(&dir.path(""), "nct6687"),
            Some(dir.path("hwmon10"))
        );
        assert_eq!(find_chip(&dir.path(""), "it87"), None);
        assert!(hwmon_dirs(Path::new("/nonexistent")).is_empty());
    }

    #[test]
    fn finds_a_devices_hwmon_folder() {
        let dir = TempDir::new("sysfs");
        dir.put("hwmon/hwmon4/name", "amdgpu");
        assert_eq!(
            first_hwmon(&dir.path("hwmon")),
            Some(dir.path("hwmon/hwmon4"))
        );
        assert_eq!(first_hwmon(&dir.path("missing")), None);
    }
}
