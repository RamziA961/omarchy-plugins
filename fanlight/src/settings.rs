//! Keeps the user's choice across logins in a small TOML file.

use crate::engine::Settings;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const HEADER: &str = "\
# fanlight settings. The panel and `fanlight` commands rewrite this file;
# hand edits are fine while the service is stopped.
";

pub fn path() -> PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(&std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
        });
    base.join("fanlight/settings.toml")
}

/// Reads saved settings. A missing file gives the defaults. A file that
/// isn't valid TOML gives the defaults too, with a warning, rather than
/// leaving the fans dark; the next change overwrites it.
pub fn load(path: &Path) -> Settings {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text).unwrap_or_else(|e| {
            eprintln!("fanlight: ignoring {}: {e}", path.display());
            Settings::default()
        }),
        Err(_) => Settings::default(),
    }
}

pub fn parse(text: &str) -> Result<Settings, toml::de::Error> {
    toml::from_str::<Settings>(text).map(Settings::sanitized)
}

pub fn format(s: &Settings) -> String {
    // Settings is a flat struct of plain values, which TOML always holds.
    HEADER.to_string() + &toml::to_string(s).expect("settings serialize to TOML")
}

/// Writes beside the file and renames over it, so a crash or full disk
/// mid-write leaves the old settings rather than half a file.
pub fn save(path: &Path, s: &Settings) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(format(s).as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Mode;

    #[test]
    fn round_trips_as_readable_toml() {
        let s = Settings {
            power: false,
            mode: Mode::Fixed,
            color: "cyan".into(),
            interval: 12.5,
            vivid: 0.4,
        };
        let text = format(&s);
        assert!(text.contains("mode = \"fixed\""), "{text}");
        assert!(text.contains("power = false"), "{text}");
        assert_eq!(parse(&text).unwrap(), s);
    }

    #[test]
    fn missing_keys_default_and_bad_values_reset() {
        assert_eq!(parse("").unwrap(), Settings::default());
        let s = parse("color = \"pink\"\ninterval = 0.0\nvivid = nan\nmode = \"fixed\"\n").unwrap();
        assert_eq!(
            s,
            Settings {
                mode: Mode::Fixed,
                ..Settings::default()
            }
        );
        assert!(parse("power = \"maybe\"").is_err());
        assert_eq!(parse("interval = 8\nvivid = 0").unwrap().interval, 8.0);
    }

    #[test]
    fn saves_atomically_and_loads_back() {
        let dir = std::env::temp_dir().join(format!("fanlight-test-{}", std::process::id()));
        let path = dir.join("nested/settings.toml");
        let s = Settings {
            color: "green".into(),
            ..Settings::default()
        };
        save(&path, &s).unwrap();
        assert_eq!(load(&path), s);
        assert!(!path.with_extension("toml.tmp").exists());
        std::fs::write(&path, "not = [valid").unwrap();
        assert_eq!(load(&path), Settings::default());
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(load(&path), Settings::default());
    }
}
