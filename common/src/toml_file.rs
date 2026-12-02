//! The TOML files the plugins keep: a config each person edits by hand in
//! `~/.config/<plugin>/`, and the choices a daemon saves in
//! `~/.local/state/<plugin>/`. Both read the same way: a missing file gives
//! the defaults, and so does a broken one, with a warning that says what's
//! wrong, rather than stopping a daemon over a typo.

use serde::Serialize;
use serde::de::{Deserialize, DeserializeOwned, Deserializer};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Puts back the default for each value that doesn't make sense. TOML can
/// check types but not ranges, so every config and state file says what
/// "makes sense" means for it; one that has nothing to check keeps the
/// default, which changes nothing.
pub trait Sanitize: Sized {
    fn sanitized(self) -> Self {
        self
    }
}

/// Parses and sanitizes. An unknown key is an error when the type says
/// `deny_unknown_fields`, as the configs do, so a misspelling is caught.
pub fn parse<T: DeserializeOwned + Sanitize>(text: &str) -> Result<T, toml::de::Error> {
    toml::from_str::<T>(text).map(T::sanitized)
}

/// What `text`, read from `path`, gives; None for a missing file. `who` is
/// the plugin's name, which starts the warning.
pub fn from_text<T>(who: &str, text: Option<&str>, path: &Path) -> T
where
    T: DeserializeOwned + Sanitize + Default,
{
    match text {
        Some(text) => parse(text).unwrap_or_else(|e| {
            eprintln!("{who}: ignoring {}: {e}", path.display());
            T::default()
        }),
        None => T::default(),
    }
}

/// A config file a daemon reads again while it runs: `refresh` reads the
/// file each time, and parses it only when the text changed, so a broken
/// config warns once rather than on every tick.
pub struct Watched<T> {
    who: String,
    path: PathBuf,
    text: Option<String>,
    value: T,
}

impl<T> Watched<T>
where
    T: DeserializeOwned + Sanitize + Default,
{
    /// Reads `path` now. `who` is the plugin's name, for warnings.
    pub fn new(who: &str, path: &Path) -> Watched<T> {
        let text = std::fs::read_to_string(path).ok();
        let value = from_text(who, text.as_deref(), path);
        Watched {
            who: who.to_string(),
            path: path.to_path_buf(),
            text,
            value,
        }
    }

    pub fn get(&self) -> &T {
        &self.value
    }

    /// Reads the file again. When it changed, takes the new config and
    /// gives back the one it replaces, for callers that act on the
    /// difference.
    pub fn refresh(&mut self) -> Option<T> {
        let text = std::fs::read_to_string(&self.path).ok();
        if text == self.text {
            return None;
        }
        let value = from_text(&self.who, text.as_deref(), &self.path);
        self.text = text;
        Some(std::mem::replace(&mut self.value, value))
    }
}

/// Reads the file at `path`, as `from_text` does.
pub fn load<T>(who: &str, path: &Path) -> T
where
    T: DeserializeOwned + Sanitize + Default,
{
    from_text(who, std::fs::read_to_string(path).ok().as_deref(), path)
}

/// `header`, a comment saying what the file is, then the values.
pub fn format<T: Serialize>(header: &str, value: &T) -> String {
    // The plugins save flat structs of plain values, which TOML always holds.
    header.to_string() + &toml::to_string(value).expect("settings serialize to TOML")
}

/// Writes beside the file and renames over it, so a crash or a full disk
/// mid-write leaves the old file rather than half of the new one.
pub fn save<T: Serialize>(path: &Path, header: &str, value: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(format(header, value).as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&tmp, path)
}

/// For a number setting: takes `65` as well as `65.0`. TOML keeps integers
/// and floats apart, and a whole number is what anyone would write. Use it
/// with `#[serde(deserialize_with = "common::toml_file::whole_or_fraction")]`.
pub fn whole_or_fraction<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    #[derive(serde::Deserialize)]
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;
    use serde::Deserialize;

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    struct Config {
        #[serde(deserialize_with = "whole_or_fraction")]
        level: f64,
        name: String,
    }

    impl Default for Config {
        fn default() -> Self {
            Config {
                level: 0.5,
                name: "x".into(),
            }
        }
    }

    impl Sanitize for Config {
        fn sanitized(self) -> Self {
            let level = if (0.0..=1.0).contains(&self.level) {
                self.level
            } else {
                0.5
            };
            Config { level, ..self }
        }
    }

    #[test]
    fn missing_keys_default_whole_numbers_read_and_bad_values_reset() {
        assert_eq!(parse::<Config>("").unwrap(), Config::default());
        assert_eq!(parse::<Config>("level = 1").unwrap().level, 1.0);
        assert_eq!(parse::<Config>("level = 0.25").unwrap().level, 0.25);
        let c: Config = parse("level = 7\nname = \"y\"").unwrap();
        assert_eq!(
            (c.level, c.name.as_str()),
            (0.5, "y"),
            "only the bad value resets"
        );
        assert!(parse::<Config>("level = \"high\"").is_err());
    }

    #[test]
    fn a_misspelling_or_broken_file_warns_and_gives_the_defaults() {
        let e = parse::<Config>("levle = 1").unwrap_err().to_string();
        assert!(e.contains("levle"), "{e}");
        let p = Path::new("x.toml");
        assert_eq!(
            from_text::<Config>("t", Some("levle = 1"), p),
            Config::default()
        );
        assert_eq!(
            from_text::<Config>("t", Some("level = [1"), p),
            Config::default()
        );
        assert_eq!(from_text::<Config>("t", None, p), Config::default());
    }

    #[test]
    fn saves_atomically_with_its_header_and_loads_back() {
        let dir = TempDir::new("toml");
        let path = dir.path("nested/settings.toml");
        assert_eq!(load::<Config>("t", &path), Config::default(), "missing");
        let c = Config {
            level: 0.75,
            name: "z".into(),
        };
        save(&path, "# saved\n", &c).unwrap();
        assert_eq!(load::<Config>("t", &path), c);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# saved\nlevel = 0.75\n"), "{text}");
        assert!(!path.with_extension("toml.tmp").exists());
        std::fs::write(&path, "level = [").unwrap();
        assert_eq!(load::<Config>("t", &path), Config::default(), "broken");
    }

    #[test]
    fn a_watched_file_is_parsed_again_only_when_it_changes() {
        let dir = TempDir::new("toml");
        let path = dir.path("x.toml");
        let mut w = Watched::<Config>::new("t", &path);
        assert_eq!(w.get(), &Config::default(), "no file yet");
        assert_eq!(w.refresh(), None);
        dir.put("x.toml", "level = 0.25");
        assert_eq!(w.refresh(), Some(Config::default()), "the old one back");
        assert_eq!(w.get().level, 0.25);
        assert_eq!(w.refresh(), None, "unchanged");
        std::fs::remove_file(&path).unwrap();
        assert!(w.refresh().is_some());
        assert_eq!(w.get(), &Config::default(), "gone again");
    }
}
