//! The palette comes from the current Omarchy theme, and the outline color
//! for the selected tile from Hyprland's active window border.

use crate::color::Rgb;
use crate::paths;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Theme color keys in hue order, so a cycle sweeps around the color wheel
/// and wraps from magenta back to red without a jump.
pub const NAMES: [&str; 7] = [
    "red", "orange", "yellow", "green", "cyan", "blue", "magenta",
];

/// Tokyo Night's colors, used for any key a theme leaves out and when
/// Omarchy isn't there at all.
const FALLBACK: [&str; 7] = [
    "#f7768e", "#eb927b", "#e0af68", "#9ece6a", "#449dab", "#7aa2f7", "#ad8ee6",
];
const FALLBACK_ACCENT: &str = "#7aa2f7";

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub palette: Vec<(String, Rgb)>,
    pub border: Rgb,
}

impl Theme {
    pub fn color(&self, name: &str) -> Option<Rgb> {
        self.palette
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, c)| *c)
    }

    pub fn index(&self, name: &str) -> Option<usize> {
        self.palette.iter().position(|(n, _)| n == name)
    }
}

/// Omarchy's shell reads the theme from `~/.local/state`, whatever
/// `$XDG_STATE_HOME` says, so fanlight does too.
pub fn colors_path() -> PathBuf {
    paths::home().join(".local/state/omarchy/current/theme/colors.toml")
}

/// Reads the theme fresh each time. A theme switch replaces the files and
/// the symlinks to them, so holding a file open or watching one inode would
/// miss it; the files are tiny, so re-reading by path is the simple answer.
pub fn load(colors: &Path) -> Theme {
    let text = std::fs::read_to_string(colors).unwrap_or_default();
    let palette_and_accent = parse_colors(&text);
    let border = hyprland_border().unwrap_or(palette_and_accent.1);
    Theme {
        palette: palette_and_accent.0,
        border,
    }
}

/// Picks the palette keys and the accent out of colors.toml. A key that's
/// missing or isn't a color, or a file that isn't valid TOML, takes Tokyo
/// Night's color for it.
pub fn parse_colors(text: &str) -> (Vec<(String, Rgb)>, Rgb) {
    let table: toml::Table = toml::from_str(text).unwrap_or_default();
    let lookup = |key: &str| table.get(key)?.as_str().and_then(Rgb::parse);
    let palette = NAMES
        .iter()
        .zip(FALLBACK)
        .map(|(name, fallback)| {
            (
                name.to_string(),
                lookup(name).unwrap_or_else(|| Rgb::parse(fallback).unwrap()),
            )
        })
        .collect();
    let accent = lookup("accent").unwrap_or_else(|| Rgb::parse(FALLBACK_ACCENT).unwrap());
    (palette, accent)
}

/// Asks Hyprland for the effective border, which includes any override the
/// user made on top of the theme. A gradient border gives its first color.
pub fn hyprland_border() -> Option<Rgb> {
    let out = Command::new("hyprctl")
        .args(["getoption", "general:col.active_border", "-j"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_border(&String::from_utf8_lossy(&out.stdout))
}

/// `hyprctl getoption general:col.active_border -j` answers
/// `{"option": ..., "gradient": "ff7aa2f7 ee00ff99 45deg", "set": true}`.
pub fn parse_border(json: &str) -> Option<Rgb> {
    #[derive(Deserialize)]
    struct BorderOption {
        gradient: String,
    }
    let option: BorderOption = serde_json::from_str(json).ok()?;
    Rgb::parse(option.gradient.split_whitespace().next()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_palette_in_hue_order_and_falls_back_per_key() {
        let (palette, accent) =
            parse_colors("accent = \"#112233\"\nred = \"#ff0000\"\nbright_red = \"#000001\"\n");
        assert_eq!(palette[0], ("red".into(), Rgb::new(255, 0, 0)));
        assert_eq!(palette[5].0, "blue");
        assert_eq!(palette[5].1.hex(), "#7aa2f7");
        assert_eq!(accent, Rgb::new(0x11, 0x22, 0x33));
    }

    #[test]
    fn single_quotes_odd_values_and_broken_files() {
        let (palette, _) = parse_colors("red = '#ff0000'\norange = 3\nyellow = \"#zzz\"\n");
        assert_eq!(palette[0].1, Rgb::new(255, 0, 0), "TOML's single quotes");
        assert_eq!(palette[1].1.hex(), "#eb927b", "not a string: the fallback");
        assert_eq!(palette[2].1.hex(), "#e0af68", "not a color: the fallback");
        let (palette, accent) = parse_colors("red = [\"#ff0000\"");
        assert_eq!(palette[0].1.hex(), "#f7768e", "broken file: every fallback");
        assert_eq!(accent.hex(), "#7aa2f7");
    }

    #[test]
    fn reads_first_color_of_hyprland_border() {
        let json = r#"{"option": "general:col.active_border", "gradient": "ff7aa2f7 ee00ff99 45deg", "set": true }"#;
        assert_eq!(parse_border(json), Some(Rgb::new(0x7a, 0xa2, 0xf7)));
        assert_eq!(parse_border("{}"), None);
        // A reply in another order, or with a single color, reads the same.
        let json = r#"{"set": true, "gradient": "ff7aa2f7 0deg", "option": "x"}"#;
        assert_eq!(parse_border(json), Some(Rgb::new(0x7a, 0xa2, 0xf7)));
        assert_eq!(parse_border("not json"), None);
    }
}
