//! The user's config, in `~/.config/halo/halo.toml`: settings set
//! once by hand rather than from the panel. halo only reads it, and the
//! daemon picks up changes within a second, without a restart. What the
//! panel sets (power, mode, color, fade time) is kept in the state file
//! instead; see `settings`.

use crate::openrgb;
use common::toml_file::{self, Sanitize, whole_or_fraction};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

pub const DEFAULT_VIVID: f64 = 1.0;
/// LEDs given to a header OpenRGB has never been told the length of. Every
/// LED shows the same color, so LEDs past the end of a strip just go unused.
pub const DEFAULT_LEDS: u32 = 120;
/// More than any fan chain on one header; the driver caps it anyway.
const MAX_LEDS: u32 = 1000;

/// A setting halo doesn't know is an error, so a misspelling is
/// reported instead of quietly doing nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// How far colors are pushed toward full saturation on their way to the
    /// fans, from 0 (the theme's own colors) to 1 (no white at all).
    #[serde(deserialize_with = "whole_or_fraction")]
    pub vivid: f64,
    /// LEDs for a header OpenRGB reports as having none.
    pub leds: u32,
    /// Where OpenRGB's server listens.
    pub openrgb: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            vivid: DEFAULT_VIVID,
            leds: DEFAULT_LEDS,
            openrgb: openrgb::DEFAULT_ADDR.into(),
        }
    }
}

impl Sanitize for Config {
    /// Puts back the default for each value that doesn't make sense, and
    /// only that one.
    fn sanitized(self) -> Config {
        let d = Config::default();
        Config {
            vivid: if (0.0..=1.0).contains(&self.vivid) {
                self.vivid
            } else {
                d.vivid
            },
            leds: if (1..=MAX_LEDS).contains(&self.leds) {
                self.leds
            } else {
                d.leds
            },
            openrgb: if self.openrgb.parse::<SocketAddr>().is_ok() {
                self.openrgb
            } else {
                d.openrgb
            },
        }
    }
}

impl Config {
    /// Whether this is the server halo runs itself, which it may
    /// restart after the machine wakes.
    pub fn own_server(&self) -> bool {
        self.openrgb == openrgb::DEFAULT_ADDR
    }
}

pub fn path() -> PathBuf {
    common::paths::config_home().join("halo/halo.toml")
}

pub fn load(path: &Path) -> Config {
    toml_file::load("halo", path)
}

pub fn parse(text: &str) -> Result<Config, toml::de::Error> {
    toml_file::parse(text)
}

pub fn from_text(text: Option<&str>, path: &Path) -> Config {
    toml_file::from_text("halo", text, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_template_gives_every_default() {
        common::testing::check_template::<Config>(include_str!("../halo.toml"), "halo.toml");
    }

    #[test]
    fn missing_keys_take_the_defaults_and_whole_numbers_read() {
        assert_eq!(parse("").unwrap(), Config::default());
        let c = parse("vivid = 0\nleds = 60").unwrap();
        assert_eq!((c.vivid, c.leds), (0.0, 60));
        assert_eq!(c.openrgb, openrgb::DEFAULT_ADDR);
    }

    #[test]
    fn a_bad_value_resets_only_itself() {
        let c = parse("vivid = 2\nleds = 60\nopenrgb = \"nowhere\"").unwrap();
        assert_eq!(c.vivid, DEFAULT_VIVID);
        assert_eq!(c.leds, 60, "the good value stays");
        assert_eq!(c.openrgb, openrgb::DEFAULT_ADDR);
        assert_eq!(parse("leds = 0").unwrap().leds, DEFAULT_LEDS);
        assert_eq!(parse("vivid = nan").unwrap().vivid, DEFAULT_VIVID);
    }

    #[test]
    fn a_misspelled_setting_is_an_error_that_names_it() {
        let e = parse("vivd = 0.5").unwrap_err().to_string();
        assert!(e.contains("vivd"), "{e}");
        let p = Path::new("halo.toml");
        assert_eq!(from_text(Some("vivd = 0.5"), p), Config::default());
        assert_eq!(from_text(Some("vivid = [1"), p), Config::default());
        assert_eq!(from_text(None, p), Config::default());
    }

    #[test]
    fn only_the_default_address_is_its_own_server() {
        assert!(Config::default().own_server());
        assert!(!parse("openrgb = \"127.0.0.1:6743\"").unwrap().own_server());
    }
}
