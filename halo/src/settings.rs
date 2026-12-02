//! Keeps the user's choice across logins in a small TOML file.

use crate::engine::Settings;
use common::toml_file;
use std::io;
use std::path::{Path, PathBuf};

const HEADER: &str = "\
# halo settings. The panel and `halo` commands rewrite this file;
# hand edits are fine while the service is stopped.
";

pub fn path() -> PathBuf {
    common::paths::state_home().join("halo/settings.toml")
}

/// Reads saved settings. A missing file gives the defaults. A file that
/// isn't valid TOML gives the defaults too, with a warning, rather than
/// leaving the fans dark; the next change overwrites it.
pub fn load(path: &Path) -> Settings {
    toml_file::load("halo", path)
}

pub fn parse(text: &str) -> Result<Settings, toml::de::Error> {
    toml_file::parse(text)
}

pub fn format(s: &Settings) -> String {
    toml_file::format(HEADER, s)
}

/// Written whole and renamed into place, so a crash mid-write leaves the
/// old settings.
pub fn save(path: &Path, s: &Settings) -> io::Result<()> {
    toml_file::save(path, HEADER, s)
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
        // vivid moved to the config; a state file from before still loads.
        assert_eq!(parse("interval = 8\nvivid = 0").unwrap().interval, 8.0);
    }

    #[test]
    fn saves_and_loads_back() {
        let dir = common::testing::TempDir::new("halo-settings");
        let path = dir.path("nested/settings.toml");
        let s = Settings {
            color: "green".into(),
            ..Settings::default()
        };
        save(&path, &s).unwrap();
        assert_eq!(load(&path), s);
        std::fs::write(&path, "not = [valid").unwrap();
        assert_eq!(load(&path), Settings::default());
    }
}
