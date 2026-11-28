//! The messages the daemon sends over its socket, one JSON object per line.
//! The bar panel parses them in QML; the CLI reads them back with serde.
//!
//! - `{"type":"state","cpu":42.1,"gpu":26.0,"feel":"cool","groups":[...],`
//!   `"warm":65.0,"hot":85.0,`
//!   `"theme":{"yellow":"#e0af68","red":"#f7768e"},"read_at":...}`
//!   to each client as soon as it connects, and to everyone after every
//!   reading, changed or not. A client that hears nothing for a few seconds
//!   knows the daemon is stuck, and `read_at` says how old a state is.
//!   Labels are the names from `groups`, but still come from hardware, so
//!   the panel shows them as plain text.
//!
//!   `control` says what airflow is doing with the fans: the mode, the
//!   profile, each fan's speed and why, and any problem. It's null when
//!   the CLI read the sensors itself because the daemon wasn't running.
//! - `{"type":"reply","ok":true}` or `{"type":"reply","ok":false,"error":"..."}`
//!   to the client that sent a command, so it knows which line answers it.
//!
//! Commands go the other way as plain lines; there's one, `profile <name>`.

use crate::config::Config;
use crate::controller::ControlState;
use crate::feel::Feel;
use crate::groups::{self, Group};
use crate::hwmon::{self, Chip, Kind};
use crate::theme::Theme;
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
    pub theme: Theme,
    /// When the sensors were read, in seconds since the Unix epoch.
    pub read_at: f64,
    pub control: Option<ControlState>,
}

/// Readings older than this are stale: the daemon reads every second, so
/// three missed readings mean it's stuck.
pub const STALE_AFTER: f64 = 3.0;

impl State {
    /// A state read just now.
    pub fn new(chips: &[Chip], config: &Config, theme: Theme) -> State {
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Message {
    State(State),
    Reply {
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
}

impl Message {
    pub fn ok() -> Message {
        Message::Reply {
            ok: true,
            error: None,
        }
    }

    pub fn error(text: impl Into<String>) -> Message {
        Message::Reply {
            ok: false,
            error: Some(text.into()),
        }
    }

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
            Theme::default(),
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
    fn a_state_goes_stale_after_three_seconds() {
        let s = state();
        assert!(!s.is_stale(s.read_at + 1.0));
        assert!(!s.is_stale(s.read_at + STALE_AFTER));
        assert!(s.is_stale(s.read_at + STALE_AFTER + 0.1));
        assert!(!s.is_stale(s.read_at - 60.0), "clock set back");
    }

    #[test]
    fn reads_back() {
        let m = Message::State(state());
        assert_eq!(serde_json::from_str::<Message>(&m.line()).unwrap(), m);
    }

    #[test]
    fn replies_are_flat_and_tagged() {
        assert_eq!(Message::ok().line(), r#"{"type":"reply","ok":true}"#);
        assert_eq!(
            Message::error("nope").line(),
            r#"{"type":"reply","ok":false,"error":"nope"}"#
        );
        for m in [Message::ok(), Message::error("nope")] {
            assert_eq!(serde_json::from_str::<Message>(&m.line()).unwrap(), m);
        }
    }
}
