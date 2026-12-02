//! What airflow, halo and pulse share: where files live, reading sysfs,
//! the Omarchy theme's colors, and the TOML config and state files.
//! Each plugin keeps its own daemon, CLI and service; this is only the
//! plumbing they'd otherwise each write again.

pub mod paths;
pub mod sysfs;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod theme;
pub mod toml_file;
