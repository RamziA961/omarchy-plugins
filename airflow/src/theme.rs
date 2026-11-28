//! The two theme colors the bar's number warms through: the current
//! Omarchy theme's yellow and red, from its `colors.toml`.
//!
//! The shell's own color object only offers foreground, accent, urgent and
//! a few more, so the daemon reads them and sends them with the readings.
//! A theme switch replaces the file, so it's read again by path each time.

use crate::paths;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Tokyo Night's, for a theme that leaves one out.
const FALLBACK_YELLOW: &str = "#e0af68";
const FALLBACK_RED: &str = "#f7768e";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub yellow: String,
    pub red: String,
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            yellow: FALLBACK_YELLOW.into(),
            red: FALLBACK_RED.into(),
        }
    }
}

/// The part of `colors.toml` airflow reads; a theme has many more keys.
#[derive(Deserialize)]
struct Colors {
    yellow: Option<String>,
    red: Option<String>,
}

/// Omarchy's shell reads the theme from `~/.local/state`, whatever
/// `$XDG_STATE_HOME` says, so airflow does too.
pub fn path() -> PathBuf {
    paths::home().join(".local/state/omarchy/current/theme/colors.toml")
}

pub fn load(path: &Path) -> Theme {
    parse(&std::fs::read_to_string(path).unwrap_or_default())
}

/// Takes each color only when it's a plain `#rrggbb`, which the panel can
/// use as it is; anything else, or a file that isn't TOML, gives the
/// fallback for that color.
pub fn parse(text: &str) -> Theme {
    let colors = toml::from_str::<Colors>(text).ok();
    let pick = |c: Option<String>, fallback: &str| match c {
        Some(hex) if is_hex(&hex) => hex.to_ascii_lowercase(),
        _ => fallback.to_string(),
    };
    let (yellow, red) = colors.map_or((None, None), |c| (c.yellow, c.red));
    Theme {
        yellow: pick(yellow, FALLBACK_YELLOW),
        red: pick(red, FALLBACK_RED),
    }
}

fn is_hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_yellow_and_red_from_a_theme() {
        let text =
            "mode = \"dark\"\naccent = \"#7aa2f7\"\nred = \"#F38BA8\"\nyellow = \"#f9e2af\"\n";
        assert_eq!(
            parse(text),
            Theme {
                yellow: "#f9e2af".into(),
                red: "#f38ba8".into()
            }
        );
    }

    #[test]
    fn a_missing_or_odd_color_takes_the_fallback() {
        assert_eq!(parse("red = \"#123456\"").yellow, FALLBACK_YELLOW);
        assert_eq!(parse("red = \"crimson\"").red, FALLBACK_RED);
        assert_eq!(parse("red = \"#12345\"").red, FALLBACK_RED);
    }

    #[test]
    fn a_broken_or_missing_file_gives_the_fallbacks() {
        assert_eq!(parse("red = [\"#123456\""), Theme::default());
        assert_eq!(
            load(Path::new("/nonexistent/colors.toml")),
            Theme::default()
        );
    }
}
