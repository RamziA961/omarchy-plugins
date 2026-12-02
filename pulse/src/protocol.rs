//! The messages the daemon sends over its socket, one JSON object per line.
//! The bar panel parses them in QML; the CLI reads them back with serde.
//! When they're sent, and how replies work, is the same for every plugin:
//! see `common::socket`.
//!
//! - `{"type":"state","cpu":{...},"memory":{...},"gpus":[...],`
//!   `"top_cpu":[...],"top_memory":[...],"busy":70.0,"maxed":90.0,`
//!   `"theme":{...},"read_at":...}` after every reading, once a second.
//!   Program and card names come from the system, so the panel shows them
//!   as plain text.
//! - `{"type":"reply",...}` to a client that sent a command. pulse takes
//!   one, `status`, which answers with the state.

use crate::cpu::Load;
use crate::memory::Usage;
use crate::procs::Program;
use common::socket::{Reply, Stamped};
use common::theme::Heat;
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
    pub theme: Heat,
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

impl Stamped for State {
    fn read_at(&self) -> f64 {
        self.read_at
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Message {
    State(State),
    Reply(Reply<State>),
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
            theme: Heat::default(),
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
        for m in [
            Message::State(state()),
            Message::Reply(Reply::ok(state())),
            Message::Reply(Reply::error("unknown command 'x'")),
        ] {
            assert_eq!(serde_json::from_str::<Message>(&m.line()).unwrap(), m);
        }
    }
}
