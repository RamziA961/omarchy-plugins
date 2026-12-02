//! The messages the daemon sends over its socket, one JSON object per line.
//! The bar panel parses them in QML; the CLI reads them back with serde.
//! When they're sent, and how replies work, is the same for every plugin:
//! see `common::socket`.
//!
//! - `{"type":"state","cpu":42.1,"gpu":26.0,"feel":"cool","groups":[...],`
//!   `"warm":65.0,"hot":85.0,`
//!   `"theme":{"yellow":"#e0af68","red":"#f7768e"},"read_at":...}`
//!   after every reading, once a second, and at once after a new profile.
//!   Labels are the names from `groups`, but still come from hardware, so
//!   the panel shows them as plain text.
//!
//!   `control` says what airflow is doing with the fans: the mode, the
//!   profile, each fan's speed and why, and any problem. It's null when
//!   the CLI read the sensors itself because the daemon wasn't running.
//! - `{"type":"reply","ok":true, ...the state}` or
//!   `{"type":"reply","ok":false,"error":"..."}` to the client that sent a
//!   command. The state in a reply to `profile <name>` already has the
//!   fans at the new profile's speeds.
//!
//! Commands go the other way as plain lines: `profile <name>`, and
//! `status`, which answers with the state.

use crate::config::Config;
use crate::controller::ControlState;
use crate::feel::Feel;
use crate::groups::{self, Group};
use crate::hwmon::{self, Chip, Kind};
use common::socket::{Reply, Stamped, unix_now};
use common::theme::Heat;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// The CPU's and the GPU's own temperatures in °C, picked out of the
    /// chips here so the panel doesn't have to know which sensor counts.
    pub cpu: Option<f64>,
    pub gpu: Option<f64>,
    /// A word for how warm the machine is, from the CPU.
    pub feel: Option<Feel>,
    /// Every reading, by the part it measures.
    pub groups: Vec<Group>,
    /// Where the bar's temperature turns yellow, then red, by the CPU in °C.
    pub warm: f64,
    pub hot: f64,
    /// The theme's yellow and red, which the shell doesn't offer itself.
    pub theme: Heat,
    /// When the sensors were read, in seconds since the Unix epoch.
    pub read_at: f64,
    pub control: Option<ControlState>,
}

impl State {
    /// A state read just now.
    pub fn new(chips: &[Chip], config: &Config, theme: Heat) -> State {
        let cpu = hwmon::main_temp(chips, Kind::Cpu);
        State {
            cpu,
            gpu: hwmon::main_temp(chips, Kind::Gpu),
            feel: cpu.map(|t| Feel::of(t, config)),
            groups: groups::arrange(chips),
            warm: config.warm,
            hot: config.hot,
            theme,
            read_at: unix_now(),
            control: None,
        }
    }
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
    /// One line of JSON. serde_json escapes newlines inside strings, so
    /// a label from hardware can't split a message.
    pub fn line(&self) -> String {
        serde_json::to_string(self).expect("messages serialize to JSON")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hwmon::{Fan, Kind, Temp};

    fn state() -> State {
        State::new(
            &[Chip {
                kind: Kind::Board,
                driver: "nct6687".into(),
                temps: vec![Temp {
                    label: "CPU \"<b>\"\n".into(),
                    celsius: 42.5,
                }],
                fans: vec![Fan {
                    label: "CPU Fan".into(),
                    rpm: 650,
                }],
            }],
            &Config::default(),
            Heat::default(),
        )
    }

    #[test]
    fn wire_format_is_one_tagged_line() {
        let line = Message::State(state()).line();
        assert!(
            line.starts_with(
                r#"{"type":"state","cpu":null,"gpu":null,"feel":null,"groups":[{"part":"board""#
            ),
            "{line}"
        );
        assert!(
            line.contains(
                r##""warm":65.0,"hot":85.0,"theme":{"yellow":"#e0af68","red":"#f7768e"},"read_at":"##
            ),
            "{line}"
        );
        assert!(!line.contains('\n'), "one message per line");
    }

    #[test]
    fn every_message_reads_back() {
        for m in [
            Message::State(state()),
            Message::Reply(Reply::ok(state())),
            Message::Reply(Reply::error("nope")),
        ] {
            assert_eq!(serde_json::from_str::<Message>(&m.line()).unwrap(), m);
        }
    }

    #[test]
    fn replies_are_flat_and_tagged() {
        let ok = Message::Reply(Reply::ok(state())).line();
        assert!(
            ok.starts_with(r#"{"type":"reply","ok":true,"cpu":"#),
            "{ok}"
        );
        assert_eq!(
            Message::Reply(Reply::error("nope")).line(),
            r#"{"type":"reply","ok":false,"error":"nope"}"#
        );
    }
}
