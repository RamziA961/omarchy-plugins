//! pulse: CPU, memory and GPU load in the Omarchy bar.

pub mod cli;
pub mod config;
pub mod cpu;
pub mod daemon;
pub mod gpu;
pub mod history;
pub mod memory;
pub mod paths;
pub mod procs;
pub mod protocol;
pub mod sampler;
pub mod sysfs;
#[cfg(test)]
mod testing;
pub mod theme;
