//! The messages the daemon sends over its socket, one JSON object per line.
//! The bar panel parses them in QML; the CLI reads them back with serde.
//!
//! `{"type":"state","cpu":{...},"memory":{...},"gpus":[...],"top_cpu":[...],`
//! `"top_memory":[...],"busy":70.0,"maxed":90.0,"theme":{...},"read_at":...}`
//! goes to each client as soon as it connects, and to everyone after every
//! reading, changed or not. A client that hears nothing for a few seconds
//! knows the daemon is stuck, and `read_at` says how old a state is.
//! Program and card names come from the system, so the panel shows them as
//! plain text. Clients send nothing back.

use crate::cpu::Load;
use crate::memory::Usage;
use crate::procs::Program;
use crate::theme::Theme;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub cpu: Cpu,
    /// None when `/proc/meminfo` can't be read.
    pub memory: Option<Memory>,
    /// The card with the most video memory first.
    pub gpus: Vec<Gpu>,
    /// The busiest programs, by CPU and by memory.
    pub top_cpu: Vec<Program>,
    pub top_memory: Vec<Program>,
    /// Where the graphs turn yellow, then red, in percent.
    pub busy: f64,
    pub maxed: f64,
    /// The theme's yellow and red, which the shell doesn't offer itself.
    pub theme: Theme,
    /// When this was read, in seconds since the Unix epoch.
    pub read_at: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cpu {
    /// Percent of the whole CPU; None until there are two readings.
    pub percent: Option<f64>,
    /// Each core's percent, in the kernel's order.
    pub cores: Vec<f64>,
    pub load: Option<Load>,
    /// `percent` each second, oldest first.
    pub history: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    #[serde(flatten)]
    pub usage: Usage,
    /// Used, in percent of the total.
    pub percent: f64,
    pub history: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gpu {
    pub name: String,
    #[serde(flatten)]
    pub reading: crate::gpu::Reading,
    /// How busy it was each second, oldest first; 0 when it couldn't say.
    pub history: Vec<f64>,
}

/// Readings older than this are stale: the daemon reads every second, so
/// three missed readings mean it's stuck.
pub const STALE_AFTER: f64 = 3.0;

impl State {
    /// Seconds since the reading, at `now` seconds since the Unix epoch.
    /// A reading from the future (the clock was set back) counts as fresh.
    pub fn age(&self, now: f64) -> f64 {
        (now - self.read_at).max(0.0)
    }

    pub fn is_stale(&self, now: f64) -> bool {
        self.age(now) > STALE_AFTER
    }
}

/// Wall-clock time, which the panel can compare too. A clock that jumps
/// only makes one reading look stale, and the next one is fresh again.
pub fn unix_now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// Tagged, so other kinds of message can join it without breaking clients.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Message {
    State(State),
}

impl Message {
    /// One line of JSON. serde_json escapes newlines inside strings, so a
    /// program's name can't split a message.
    pub fn line(&self) -> String {
        serde_json::to_string(self).expect("messages serialize to JSON")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        State {
            cpu: Cpu {
                percent: Some(12.5),
                cores: vec![10.0, 15.0],
                load: Some(Load {
                    one: 0.5,
                    five: 0.4,
                    fifteen: 0.3,
                }),
                history: vec![10.0, 12.5],
            },
            memory: Some(Memory {
                usage: Usage {
                    total: 100,
                    used: 40,
                    available: 60,
                    cache: 30,
                    swap_total: 0,
                    swap_used: 0,
                },
                percent: 40.0,
                history: vec![40.0],
            }),
            gpus: vec![Gpu {
                name: "Radeon \"RX\"\n".into(),
                reading: crate::gpu::Reading {
                    busy: Some(6.0),
                    ..Default::default()
                },
                history: vec![6.0],
            }],
            top_cpu: vec![Program {
                name: "cargo".into(),
                count: 1,
                cpu: 8.0,
                memory: 1,
            }],
            top_memory: vec![],
            busy: 70.0,
            maxed: 90.0,
            theme: Theme::default(),
            read_at: 1_700_000_000.25,
        }
    }

    #[test]
    fn wire_format_is_one_tagged_line() {
        let line = Message::State(state()).line();
        assert!(
            line.starts_with(
                r#"{"type":"state","cpu":{"percent":12.5,"cores":[10.0,15.0],"load":{"one":0.5"#
            ),
            "{line}"
        );
        assert!(
            line.contains(r#""memory":{"total":100,"used":40,"available":60,"cache":30,"swap_total":0,"swap_used":0,"percent":40.0,"history":[40.0]}"#),
            "{line}"
        );
        assert!(
            line.contains(r#""gpus":[{"name":"Radeon \"RX\"\n","busy":6.0,"vram_used":null"#),
            "{line}"
        );
        assert!(!line.contains('\n'), "one message per line");
    }

    #[test]
    fn reads_back() {
        let m = Message::State(state());
        assert_eq!(serde_json::from_str::<Message>(&m.line()).unwrap(), m);
    }

    #[test]
    fn a_state_goes_stale_after_three_seconds() {
        let s = state();
        assert!(!s.is_stale(s.read_at + STALE_AFTER));
        assert!(s.is_stale(s.read_at + STALE_AFTER + 0.1));
        assert!(!s.is_stale(s.read_at - 60.0), "clock set back");
    }
}
