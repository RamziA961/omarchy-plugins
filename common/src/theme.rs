//! The current Omarchy theme's colors, from its `colors.toml`.
//!
//! The shell's own color object only offers foreground, accent, urgent and
//! a few more, so a daemon reads the others it needs here and sends them
//! with its state. A theme switch replaces the file, so it's read again by
//! path each time; it's tiny.

use crate::paths;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Omarchy's shell reads the theme from `~/.local/state`, whatever
/// `$XDG_STATE_HOME` says, so the plugins do too.
pub fn path() -> PathBuf {
    paths::home().join(".local/state/omarchy/current/theme/colors.toml")
}

/// Every string in `colors.toml`, such as `red = "#f7768e"`, by key. A
/// file that's missing or isn't valid TOML has none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Colors(toml::Table);

impl Colors {
    pub fn load(path: &Path) -> Colors {
        Colors::parse(&std::fs::read_to_string(path).unwrap_or_default())
    }

    pub fn parse(text: &str) -> Colors {
        Colors(toml::from_str(text).unwrap_or_default())
    }

    /// The value as written, for a plugin that reads more forms of color
    /// than `#rrggbb`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key)?.as_str()
    }

    /// The color when it's a plain `#rrggbb`, which a panel can use as it
    /// is, in lower case; otherwise `fallback`.
    pub fn hex_or(&self, key: &str, fallback: &str) -> String {
        match self.get(key) {
            Some(hex) if is_hex(hex) => hex.to_ascii_lowercase(),
            _ => fallback.to_string(),
        }
    }
}

fn is_hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// Tokyo Night's, for a theme that leaves one out.
const FALLBACK_YELLOW: &str = "#e0af68";
const FALLBACK_RED: &str = "#f7768e";

/// The theme's yellow and red, which a figure in the bar turns as it rises:
/// airflow's temperature, pulse's load.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Heat {
    pub yellow: String,
    pub red: String,
}

impl Default for Heat {
    fn default() -> Self {
        Heat {
            yellow: FALLBACK_YELLOW.into(),
            red: FALLBACK_RED.into(),
        }
    }
}

impl Heat {
    pub fn of(colors: &Colors) -> Heat {
        Heat {
            yellow: colors.hex_or("yellow", FALLBACK_YELLOW),
            red: colors.hex_or("red", FALLBACK_RED),
        }
    }

    /// The current theme's, from `colors.toml` at `path`.
    pub fn load(path: &Path) -> Heat {
        Heat::of(&Colors::load(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_yellow_and_red_from_a_theme() {
        let text =
            "mode = \"dark\"\naccent = \"#7aa2f7\"\nred = \"#F38BA8\"\nyellow = \"#f9e2af\"\n";
        assert_eq!(
            Heat::of(&Colors::parse(text)),
            Heat {
                yellow: "#f9e2af".into(),
                red: "#f38ba8".into()
            }
        );
    }

    #[test]
    fn a_missing_odd_or_broken_color_takes_the_fallback() {
        assert_eq!(
            Heat::of(&Colors::parse("red = \"#123456\"")).yellow,
            FALLBACK_YELLOW
        );
        assert_eq!(
            Heat::of(&Colors::parse("red = \"crimson\"")).red,
            FALLBACK_RED
        );
        assert_eq!(
            Heat::of(&Colors::parse("red = \"#12345\"")).red,
            FALLBACK_RED
        );
        assert_eq!(
            Heat::of(&Colors::parse("red = [\"#123456\"")),
            Heat::default()
        );
        assert_eq!(
            Heat::load(Path::new("/nonexistent/colors.toml")),
            Heat::default()
        );
    }

    #[test]
    fn colors_keep_strings_as_written() {
        let c = Colors::parse("red = '#ff0000'\norange = 3\nblue = \"ff7aa2f7\"");
        assert_eq!(c.get("red"), Some("#ff0000"), "TOML's single quotes");
        assert_eq!(c.get("orange"), None, "not a string");
        assert_eq!(c.get("blue"), Some("ff7aa2f7"));
        assert_eq!(c.hex_or("blue", "#000000"), "#000000");
    }
}
