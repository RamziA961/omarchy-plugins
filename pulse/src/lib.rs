//! pulse: CPU, memory and GPU load in the Omarchy bar. Paths, sysfs, the
//! theme and the TOML files come from `common`.

pub mod cli;
pub mod config;
pub mod cpu;
pub mod daemon;
pub mod gpu;
pub mod history;
pub mod memory;
pub mod procs;
pub mod protocol;
pub mod sampler;
#[cfg(test)]
mod testing;
