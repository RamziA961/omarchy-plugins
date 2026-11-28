//! airflow: temperatures and fan speeds in the Omarchy bar.

pub mod cli;
pub mod config;
pub mod control;
pub mod controller;
pub mod daemon;
pub mod fanchip;
pub mod feel;
pub mod groups;
pub mod hwmon;
pub mod paths;
pub mod protocol;
pub mod settings;
pub mod sysfs;
#[cfg(test)]
mod testing;
pub mod theme;
