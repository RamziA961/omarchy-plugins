//! Helpers the plugins' tests share: throwaway folders laid out like `/sys`
//! or `/proc`, and the check that a config template stays in step with the
//! defaults. Nothing here touches the real machine. Built for tests only:
//! plugins turn on the `testing` feature in their dev-dependencies.

use crate::toml_file::Sanitize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fmt::Debug;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

/// A folder of its own under the system's temp folder, removed when
/// dropped. `tag` only makes a leftover easy to trace.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> TempDir {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "omarchy-plugins-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    /// A path inside the folder; "" for the folder itself.
    pub fn path(&self, rel: &str) -> PathBuf {
        if rel.is_empty() {
            self.0.clone()
        } else {
            self.0.join(rel)
        }
    }

    /// Writes `value` and a newline, as sysfs reads back, making any
    /// folders on the way.
    pub fn put(&self, rel: &str, value: &str) {
        let path = self.path(rel);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(path, format!("{value}\n")).unwrap();
    }

    /// The file's value, trimmed.
    pub fn get(&self, rel: &str) -> String {
        std::fs::read_to_string(self.path(rel))
            .unwrap()
            .trim()
            .to_string()
    }

    /// Writes each `(file, value)` into folder `dir`.
    pub fn files(&self, dir: &str, files: &[(&str, &str)]) {
        for (name, value) in files {
            self.put(&format!("{dir}/{name}"), value);
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Checks a config template that `bin/install` copies into place: it's
/// valid, it gives exactly the defaults, those are sane, and it sets every
/// setting there is and none that isn't, tables' keys included. `name` is
/// the file's name, for the messages.
pub fn check_template<T>(template: &str, name: &str)
where
    T: DeserializeOwned + Serialize + Sanitize + Default + PartialEq + Debug + Clone,
{
    let parsed: T = toml::from_str(template).unwrap_or_else(|e| panic!("{name} isn't valid: {e}"));
    assert_eq!(parsed, T::default(), "{name} doesn't give the defaults");
    assert_eq!(
        parsed.clone().sanitized(),
        parsed,
        "{name}'s values aren't sane"
    );
    let written: toml::Table = toml::from_str(template).unwrap();
    let every: toml::Table = toml::from_str(&toml::to_string(&T::default()).unwrap()).unwrap();
    same_keys(&written, &every, name, "");
}

fn same_keys(got: &toml::Table, want: &toml::Table, name: &str, at: &str) {
    for key in want.keys() {
        assert!(got.contains_key(key), "{name} is missing `{at}{key}`");
    }
    for (key, value) in got {
        let Some(other) = want.get(key) else {
            panic!("{name} has unknown `{at}{key}`");
        };
        if let (Some(a), Some(b)) = (value.as_table(), other.as_table()) {
            same_keys(a, b, name, &format!("{at}{key}."));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    struct Config {
        a: u32,
        inner: Inner,
    }

    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    struct Inner {
        b: bool,
    }

    impl Sanitize for Config {}

    #[test]
    fn a_complete_template_passes() {
        check_template::<Config>("a = 0\n[inner]\nb = false\n", "t.toml");
    }

    #[test]
    #[should_panic(expected = "t.toml is missing `inner.b`")]
    fn a_missing_key_inside_a_table_fails() {
        check_template::<Config>("a = 0\n[inner]\n", "t.toml");
    }

    #[test]
    #[should_panic(expected = "doesn't give the defaults")]
    fn a_template_that_differs_from_the_defaults_fails() {
        check_template::<Config>("a = 1\n[inner]\nb = false\n", "t.toml");
    }

    #[test]
    fn temp_dirs_write_read_and_clean_up() {
        let dir = TempDir::new("testing");
        dir.files("a/b", &[("x", " 1 ")]);
        assert_eq!(dir.get("a/b/x"), "1");
        let path = dir.path("");
        drop(dir);
        assert!(!path.exists());
    }
}
