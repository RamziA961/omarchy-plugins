//! The user's config, in `~/.config/airflow/airflow.toml`. airflow only
//! reads it; it's for editing by hand, and the daemon picks up changes on
//! its next reading without a restart.

use serde::{Deserialize, Deserializer, Serialize};
use std::path::{Path, PathBuf};

/// The CPU temperature in °C where the bar's number turns the theme's
/// yellow, then red.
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
    pub control: Control,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            warm: DEFAULT_WARM,
            hot: DEFAULT_HOT,
            control: Control::default(),
        }
    }
}

/// What airflow does with the fans.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// Only reads them; the BIOS runs every fan.
    Off,
    /// Works out the speeds it would set and logs them, and sets nothing.
    DryRun,
    /// Sets the speeds of the fans in `fans`.
    On,
}

/// The `[control]` table. Its defaults drive nothing: no fan is listed and
/// the mode is off, so a missing or broken config always leaves the fans
/// to the BIOS.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Control {
    pub mode: Mode,
    /// The fans airflow may drive, by the names `airflow sensors` shows or
    /// the fan chip's own.
    pub fans: Vec<String>,
    /// The slowest airflow ever runs them, in percent.
    #[serde(deserialize_with = "whole_or_fraction")]
    pub min: f64,
}

pub const DEFAULT_MIN: f64 = 25.0;
/// A chip has 8 headers at most; more names than that is a broken list.
const MAX_FANS: usize = 8;

impl Default for Control {
    fn default() -> Self {
        Control {
            mode: Mode::Off,
            fans: Vec::new(),
            min: DEFAULT_MIN,
        }
    }
}

impl Config {
    /// Puts back the defaults for values that don't make sense: the
    /// thresholds out of range or yellow at or above red, a minimum outside
    /// 0–100%, or more fans than a chip has.
    pub fn sanitized(self) -> Config {
        let d = Config::default();
        let sane_heat =
            SANE.contains(&self.warm) && SANE.contains(&self.hot) && self.warm < self.hot;
        let (warm, hot) = if sane_heat {
            (self.warm, self.hot)
        } else {
            (d.warm, d.hot)
        };
        let mut control = self.control;
        if !(0.0..=100.0).contains(&control.min) {
            control.min = DEFAULT_MIN;
        }
        if control.fans.len() > MAX_FANS {
            control = Control::default();
        }
        Config { warm, hot, control }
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

    /// Every key in `want`, tables' keys included, is in `got` and the
    /// other way round.
    fn same_keys(got: &toml::Table, want: &toml::Table, at: &str) {
        for key in want.keys() {
            assert!(got.contains_key(key), "airflow.toml is missing `{at}{key}`");
        }
        for (key, value) in got {
            let Some(other) = want.get(key) else {
                panic!("airflow.toml has unknown `{at}{key}`");
            };
            if let (Some(a), Some(b)) = (value.as_table(), other.as_table()) {
                same_keys(a, b, &format!("{at}{key}."));
            }
        }
    }

    #[test]
    fn the_template_sets_every_setting() {
        let table: toml::Table = toml::from_str(TEMPLATE).unwrap();
        let written = toml::to_string(&Config::default()).unwrap();
        let every: toml::Table = toml::from_str(&written).unwrap();
        same_keys(&table, &every, "");
    }

    #[test]
    fn control_is_off_and_drives_nothing_by_default() {
        let c = Config::default().control;
        assert_eq!(c.mode, Mode::Off);
        assert!(c.fans.is_empty());
        // So a broken config hands the fans to the BIOS, never the reverse.
        let broken = from_text(Some("[control]\nmode = \"onn\""), Path::new("airflow.toml"));
        assert_eq!(broken.control.mode, Mode::Off);
    }

    #[test]
    fn reads_the_control_table() {
        let c =
            parse("[control]\nmode = \"dry-run\"\nfans = [\"System fan 2\"]\nmin = 30").unwrap();
        assert_eq!(c.control.mode, Mode::DryRun);
        assert_eq!(c.control.fans, ["System fan 2"]);
        assert_eq!(c.control.min, 30.0);
        assert!(
            parse("[control]\nspeed = 3").is_err(),
            "unknown keys inside it too"
        );
    }

    #[test]
    fn a_bad_minimum_or_list_is_reset_without_touching_the_rest() {
        let c = parse("warm = 60\n[control]\nmode = \"on\"\nmin = 150").unwrap();
        assert_eq!(
            (c.warm, c.control.mode, c.control.min),
            (60.0, Mode::On, DEFAULT_MIN)
        );
        let many: Vec<String> = (0..9).map(|i| format!("\"Fan {i}\"")).collect();
        let c = parse(&format!(
            "[control]\nmode = \"on\"\nfans = [{}]",
            many.join(",")
        ))
        .unwrap();
        assert_eq!(c.control, Control::default());
        // And bad thresholds don't turn control off.
        let c = parse("warm = 90\nhot = 80\n[control]\nmode = \"on\"").unwrap();
        assert_eq!((c.warm, c.control.mode), (DEFAULT_WARM, Mode::On));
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
    fn nonsense_thresholds_fall_back_to_the_defaults() {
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
