//! Where airflow keeps things: the folders the XDG base directory spec
//! names, falling back to their usual places under `$HOME` when a variable
//! is unset or empty.

use std::path::{Path, PathBuf};

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

/// `$XDG_CONFIG_HOME`, or `~/.config`: files people edit.
pub fn config_home() -> PathBuf {
    xdg("XDG_CONFIG_HOME").unwrap_or_else(|| home().join(".config"))
}

/// `$XDG_STATE_HOME`, or `~/.local/state`: files programs keep for
/// themselves, such as airflow's saved profile and Omarchy's theme.
pub fn state_home() -> PathBuf {
    xdg("XDG_STATE_HOME").unwrap_or_else(|| home().join(".local/state"))
}

/// `$XDG_RUNTIME_DIR`, or a per-user name in the system's temp folder:
/// where the socket lives.
pub fn runtime_file(name: &str) -> PathBuf {
    match xdg("XDG_RUNTIME_DIR") {
        Some(dir) => dir.join(name),
        None => std::env::temp_dir().join(format!("{}-{name}", home_owner_uid())),
    }
}

fn xdg(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The real uid would need libc; the owner of $HOME is the same person and
/// needs only std.
fn home_owner_uid() -> u32 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(Path::new(&home()))
        .map(|m| m.uid())
        .unwrap_or(0)
}
