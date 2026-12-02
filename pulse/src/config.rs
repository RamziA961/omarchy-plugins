//! The user's config, in `~/.config/pulse/pulse.toml`. pulse only reads
//! it; it's for editing by hand, and the daemon picks up changes on its
//! next reading without a restart.

use crate::paths;
use serde::{Deserialize, Deserializer, Serialize};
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

impl Config {
    /// Puts back the defaults when the thresholds don't make sense: outside
    /// 1–100%, or yellow at or above red.
    pub fn sanitized(self) -> Config {
        let sane = |p: f64| (1.0..=100.0).contains(&p);
        if sane(self.busy) && sane(self.maxed) && self.busy < self.maxed {
            self
        } else {
            Config::default()
        }
    }
}

/// Takes `70` as well as `70.0`. TOML keeps integers and floats apart, and
/// a whole number is what anyone would write here.
fn whole_or_fraction<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Number {
        Float(f64),
        Int(i64),
    }
    Ok(match Number::deserialize(d)? {
        Number::Float(f) => f,
        Number::Int(i) => i as f64,
    })
}

pub fn path() -> PathBuf {
    paths::config_home().join("pulse/pulse.toml")
}

/// Reads and parses the config at `path`, as `from_text` does.
pub fn load(path: &Path) -> Config {
    from_text(std::fs::read_to_string(path).ok().as_deref(), path)
}

pub fn parse(text: &str) -> Result<Config, toml::de::Error> {
    toml::from_str::<Config>(text).map(Config::sanitized)
}

/// A missing file gives the defaults. So does one that isn't valid TOML or
/// names a setting pulse doesn't know, with a warning that says which,
/// rather than stopping the daemon over a typo.
pub fn from_text(text: Option<&str>, path: &Path) -> Config {
    match text {
        Some(text) => parse(text).unwrap_or_else(|e| {
            eprintln!("pulse: ignoring {}: {e}", path.display());
            Config::default()
        }),
        None => Config::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The template bin/install copies into place. It must stay valid and
    /// show the same values pulse uses when a setting is left out.
    const TEMPLATE: &str = include_str!("../pulse.toml");

    #[test]
    fn the_template_parses_to_the_defaults() {
        let parsed: Config = toml::from_str(TEMPLATE).expect("pulse.toml is valid TOML");
        assert_eq!(parsed, Config::default());
        assert_eq!(
            parsed.clone().sanitized(),
            parsed,
            "the template's values are sane"
        );
    }

    #[test]
    fn the_template_sets_every_setting() {
        let table: toml::Table = toml::from_str(TEMPLATE).unwrap();
        let written = toml::to_string(&Config::default()).unwrap();
        let every: toml::Table = toml::from_str(&written).unwrap();
        let mut got: Vec<&String> = table.keys().collect();
        let mut want: Vec<&String> = every.keys().collect();
        got.sort();
        want.sort();
        assert_eq!(got, want);
    }

    #[test]
    fn missing_keys_take_the_defaults_and_whole_numbers_read() {
        assert_eq!(parse("").unwrap(), Config::default());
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
        assert!(parse("busy = \"high\"").is_err());
    }

    #[test]
    fn a_misspelled_setting_is_an_error_that_names_it() {
        let e = parse("bussy = 60").unwrap_err().to_string();
        assert!(e.contains("bussy"), "{e}");
        let p = Path::new("pulse.toml");
        assert_eq!(from_text(Some("bussy = 60"), p), Config::default());
        assert_eq!(from_text(Some("busy = [6"), p), Config::default());
        assert_eq!(from_text(None, p), Config::default());
    }
}
