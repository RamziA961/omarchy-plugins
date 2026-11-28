//! The user's config, in `~/.config/airflow/airflow.toml`. airflow only
//! reads it; it's for editing by hand, and the daemon picks up changes on
//! its next reading without a restart.

use serde::{Deserialize, Deserializer, Serialize};
use std::path::{Path, PathBuf};

/// Where the bar icon turns the theme's yellow, then red, by the CPU's
/// temperature in °C.
pub const DEFAULT_WARM: f64 = 65.0;
pub const DEFAULT_HOT: f64 = 85.0;
/// No CPU runs cooler than this at rest or survives hotter than that.
const SANE: std::ops::RangeInclusive<f64> = 30.0..=110.0;

/// A setting airflow doesn't know is an error, so a misspelling such as
/// `warn` is reported instead of quietly doing nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    #[serde(deserialize_with = "whole_or_fraction")]
    pub warm: f64,
    #[serde(deserialize_with = "whole_or_fraction")]
    pub hot: f64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            warm: DEFAULT_WARM,
            hot: DEFAULT_HOT,
        }
    }
}

impl Config {
    /// Puts back the defaults when the two don't make sense together:
    /// out of range, or yellow at or above red.
    pub fn sanitized(self) -> Config {
        if SANE.contains(&self.warm) && SANE.contains(&self.hot) && self.warm < self.hot {
            self
        } else {
            Config::default()
        }
    }
}

/// Takes `65` as well as `65.0`. TOML keeps integers and floats apart, and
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
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(&std::env::var_os("HOME").unwrap_or_default()).join(".config")
        });
    base.join("airflow/airflow.toml")
}

/// Reads and parses the config at `path`, as `from_text` does.
pub fn load(path: &Path) -> Config {
    from_text(std::fs::read_to_string(path).ok().as_deref(), path)
}

pub fn parse(text: &str) -> Result<Config, toml::de::Error> {
    toml::from_str::<Config>(text).map(Config::sanitized)
}

/// A missing file gives the defaults. So does one that isn't valid TOML or
/// names a setting airflow doesn't know, with a warning that says which,
/// rather than stopping the daemon over a typo.
pub fn from_text(text: Option<&str>, path: &Path) -> Config {
    match text {
        Some(text) => parse(text).unwrap_or_else(|e| {
            eprintln!("airflow: ignoring {}: {e}", path.display());
            Config::default()
        }),
        None => Config::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The template bin/install copies into place. It must stay valid and
    /// show the same values airflow uses when a setting is left out.
    const TEMPLATE: &str = include_str!("../airflow.toml");

    #[test]
    fn the_template_parses_to_the_defaults() {
        let parsed: Config = toml::from_str(TEMPLATE).expect("airflow.toml is valid TOML");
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
        for key in every.keys() {
            assert!(table.contains_key(key), "airflow.toml is missing `{key}`");
        }
        for key in table.keys() {
            assert!(every.contains_key(key), "airflow.toml has unknown `{key}`");
        }
    }

    #[test]
    fn missing_keys_take_the_defaults() {
        assert_eq!(parse("").unwrap(), Config::default());
        assert_eq!(parse("warm = 60").unwrap().hot, DEFAULT_HOT);
    }

    #[test]
    fn whole_numbers_and_fractions_both_read() {
        let c = parse("warm = 70\nhot = 92.5").unwrap();
        assert_eq!((c.warm, c.hot), (70.0, 92.5));
    }

    #[test]
    fn nonsense_falls_back_to_the_defaults() {
        assert_eq!(parse("warm = 90\nhot = 80").unwrap(), Config::default());
        assert_eq!(parse("hot = 500").unwrap(), Config::default());
        assert_eq!(parse("warm = nan").unwrap(), Config::default());
        assert!(parse("warm = \"hot\"").is_err());
    }

    #[test]
    fn a_misspelled_setting_is_an_error_that_names_it() {
        let e = parse("warn = 60").unwrap_err().to_string();
        assert!(e.contains("warn"), "{e}");
        assert_eq!(
            from_text(Some("warn = 60"), Path::new("airflow.toml")),
            Config::default()
        );
    }

    #[test]
    fn a_broken_file_gives_the_defaults() {
        let p = Path::new("airflow.toml");
        assert_eq!(from_text(Some("warm = [65"), p), Config::default());
        assert_eq!(from_text(None, p), Config::default());
    }
}
