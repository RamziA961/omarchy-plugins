//! Reading the kernel's sysfs files: one small value per file.

use std::path::{Path, PathBuf};

/// A file's value, trimmed; None when it can't be read or is empty.
pub fn read(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// A file's value as a whole number. A value that can't be read right now
/// (a sleeping GPU answers with an error) gives None rather than zero.
pub fn read_number(path: &Path) -> Option<i64> {
    read(path)?.parse().ok()
}

/// The first `hwmonN` folder under `dir`, as a device's own `hwmon` folder
/// holds; a GPU has one.
pub fn first_hwmon(dir: &Path) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("hwmon"))
        })
        .collect();
    dirs.sort();
    dirs.into_iter().next()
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
