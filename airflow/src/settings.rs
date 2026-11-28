//! The profile picked in the panel or with `airflow profile`, kept across
//! logins in `~/.local/state/airflow/settings.toml`. airflow writes this
//! file; the config in `~/.config` is the one for editing by hand.

use crate::control::Profile;
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const HEADER: &str = "\
# airflow's saved choices. The panel and `airflow profile` rewrite this
# file; settings for editing by hand are in ~/.config/airflow/airflow.toml.
";

/// Anything missing or unreadable means the BIOS keeps the fans.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub profile: Profile,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            profile: Profile::Bios,
        }
    }
}

pub fn path() -> PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(&std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
        });
    base.join("airflow/settings.toml")
}

/// A missing file gives the defaults, and so does a broken one, with a
/// warning; the next change overwrites it.
pub fn load(path: &Path) -> Settings {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).unwrap_or_else(|e| {
            eprintln!("airflow: ignoring {}: {e}", path.display());
            Settings::default()
        }),
        Err(_) => Settings::default(),
    }
}

/// Writes beside the file and renames over it, so a crash or a full disk
/// mid-write leaves the old settings rather than half a file.
pub fn save(path: &Path, s: &Settings) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = HEADER.to_string() + &toml::to_string(s).expect("settings serialize to TOML");
    let tmp = path.with_extension("toml.tmp");
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_atomically_and_loads_back() {
        let dir = std::env::temp_dir().join(format!("airflow-settings-{}", std::process::id()));
        let path = dir.join("nested/settings.toml");
        assert_eq!(load(&path), Settings::default(), "missing gives BIOS");
        let s = Settings {
            profile: Profile::Quiet,
        };
        save(&path, &s).unwrap();
        assert_eq!(load(&path), s);
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("profile = \"quiet\"")
        );
        assert!(!path.with_extension("toml.tmp").exists());
        std::fs::write(&path, "profile = \"loud\"").unwrap();
        assert_eq!(load(&path), Settings::default(), "broken gives BIOS");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
