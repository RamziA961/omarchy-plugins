//! The profile picked in the panel or with `airflow profile`, kept across
//! logins in `~/.local/state/airflow/settings.toml`. airflow writes this
//! file; the config in `~/.config` is the one for editing by hand.

use crate::control::Profile;
use common::toml_file::{self, Sanitize};
use serde::{Deserialize, Serialize};
use std::io;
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

/// Every profile the file can name is a valid one.
impl Sanitize for Settings {}

pub fn path() -> PathBuf {
    common::paths::state_home().join("airflow/settings.toml")
}

/// A missing file gives the defaults, and so does a broken one, with a
/// warning; the next change overwrites it.
pub fn load(path: &Path) -> Settings {
    toml_file::load("airflow", path)
}

/// Written whole and renamed into place, so a crash mid-write leaves the
/// old settings.
pub fn save(path: &Path, s: &Settings) -> io::Result<()> {
    toml_file::save(path, HEADER, s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_atomically_and_loads_back() {
        let dir = crate::testing::TempDir::new("settings");
        let path = dir.path("nested/settings.toml");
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
    }
}
