//! The messages the daemon sends over its socket, one JSON object per line.
//! The bar panel parses them in QML; the CLI reads them back with serde.
//!
//! - `{"type":"state","chips":[...],"warm":65.0,"hot":85.0}` to each client
//!   as soon as it connects, and to everyone whenever a reading or the
//!   config changes.
//!
//! airflow only reports for now, so nothing goes the other way.

use crate::config::Config;
use crate::hwmon::Chip;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub chips: Vec<Chip>,
    /// Where the bar icon turns yellow, then red, by the CPU in °C.
    pub warm: f64,
    pub hot: f64,
}

impl State {
    pub fn new(chips: Vec<Chip>, config: &Config) -> State {
        State {
            chips,
            warm: config.warm,
            hot: config.hot,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Message {
    State(State),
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
            vec![Chip {
                kind: Kind::Board,
                driver: "nct6687".into(),
                temps: vec![Temp {
                    label: "CPU \"<b>\"\n".into(),
                    celsius: 42.5,
                }],
                fans: vec![Fan {
                    label: "CPU Fan".into(),
                    rpm: 650,
                    channel: 1,
                }],
                path: Default::default(),
            }],
            &Config::default(),
        )
    }

    #[test]
    fn wire_format_is_one_tagged_line() {
        let line = Message::State(state()).line();
        assert!(
            line.starts_with(r#"{"type":"state","chips":[{"kind":"board""#),
            "{line}"
        );
        assert!(line.ends_with(r#""warm":65.0,"hot":85.0}"#), "{line}");
        assert!(!line.contains('\n'), "one message per line");
        assert!(
            !line.contains("path"),
            "the sysfs path stays inside the daemon"
        );
    }

    #[test]
    fn reads_back() {
        let m = Message::State(state());
        assert_eq!(serde_json::from_str::<Message>(&m.line()).unwrap(), m);
    }
}
