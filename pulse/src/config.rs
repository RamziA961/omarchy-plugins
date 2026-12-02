//! The user's config, in `~/.config/pulse/pulse.toml`. pulse only reads
//! it; it's for editing by hand, and the daemon picks up changes on its
//! next reading without a restart. Reading it, and what a missing or broken
//! file gives, is `common::toml_file`'s.

use common::toml_file::{self, Sanitize, whole_or_fraction};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The load, in percent, where the graphs turn the theme's yellow, then
/// red.
pub const DEFAULT_BUSY: f64 = 70.0;
pub const DEFAULT_MAXED: f64 = 90.0;

/// A setting pulse doesn't know is an error, so a misspelling such as
/// `bussy` is reported instead of quietly doing nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    #[serde(deserialize_with = "whole_or_fraction")]
    pub busy: f64,
    #[serde(deserialize_with = "whole_or_fraction")]
    pub maxed: f64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            busy: DEFAULT_BUSY,
            maxed: DEFAULT_MAXED,
        }
    }
}

impl Sanitize for Config {
    /// Puts back the defaults when the thresholds don't make sense: outside
    /// 1–100%, or yellow at or above red.
    fn sanitized(self) -> Config {
        let sane = |p: f64| (1.0..=100.0).contains(&p);
        if sane(self.busy) && sane(self.maxed) && self.busy < self.maxed {
            self
        } else {
            Config::default()
        }
    }
}

pub fn path() -> PathBuf {
    common::paths::config_home().join("pulse/pulse.toml")
}

pub fn load(path: &Path) -> Config {
    toml_file::load("pulse", path)
}

pub fn from_text(text: Option<&str>, path: &Path) -> Config {
    toml_file::from_text("pulse", text, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Config, toml::de::Error> {
        toml_file::parse(text)
    }

    #[test]
    fn the_template_gives_every_default() {
        common::testing::check_template::<Config>(include_str!("../pulse.toml"), "pulse.toml");
    }

    #[test]
    fn missing_keys_take_the_defaults_and_whole_numbers_read() {
        let c = parse("busy = 60\nmaxed = 85.5").unwrap();
        assert_eq!((c.busy, c.maxed), (60.0, 85.5));
        assert_eq!(parse("busy = 50").unwrap().maxed, DEFAULT_MAXED);
    }

    #[test]
    fn nonsense_thresholds_fall_back_to_the_defaults() {
        assert_eq!(parse("busy = 95").unwrap(), Config::default());
        assert_eq!(parse("maxed = 150").unwrap(), Config::default());
        assert_eq!(parse("busy = 0").unwrap(), Config::default());
        assert_eq!(parse("busy = nan").unwrap(), Config::default());
    }

    #[test]
    fn a_misspelled_setting_gives_the_defaults() {
        assert!(parse("bussy = 60").is_err());
        assert_eq!(
            from_text(Some("bussy = 60"), Path::new("pulse.toml")),
            Config::default()
        );
    }
}
