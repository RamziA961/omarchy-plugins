//! The messages the daemon sends over its socket, one JSON object per line.
//! The bar panel parses them in QML; the CLI reads them back with serde.
//!
//! - `{"type":"state", ...}` to everyone when anything changes, and to each
//!   client as soon as it connects;
//! - `{"type":"reply","ok":true, ...state}` or
//!   `{"type":"reply","ok":false,"error":"..."}` to the client that sent a
//!   command, so the CLI knows which line answers it;
//! - `{"type":"color","current":"#rrggbb"}` a few times a second while the
//!   color moves, for the bar icon.
//!
//! Commands go the other way as plain lines, such as `color blue`.

use crate::engine::Mode;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Swatch {
    pub name: String,
    pub hex: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub power: bool,
    pub mode: Mode,
    pub color: String,
    pub interval: f64,
    pub vivid: f64,
    /// The theme's own colors, as the panel shows them.
    pub palette: Vec<Swatch>,
    /// Hyprland's active window border, for outlining the selected tile.
    pub border: String,
    /// The theme-space color showing now, before it's made vivid.
    pub current: String,
    pub connected: bool,
    /// OpenRGB device names. They come from hardware, so the panel shows
    /// them as plain text.
    pub devices: Vec<String>,
    /// Why the lights can't be driven, in a sentence; empty when they can.
    pub problem: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Present on success, so a command's answer is also the new state.
    #[serde(flatten)]
    pub state: Option<State>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Message {
    State(State),
    Reply(Reply),
    Color { current: String },
}

impl Message {
    pub fn ok(state: State) -> Message {
        Message::Reply(Reply {
            ok: true,
            error: None,
            state: Some(state),
        })
    }

    pub fn error(text: impl Into<String>) -> Message {
        Message::Reply(Reply {
            ok: false,
            error: Some(text.into()),
            state: None,
        })
    }

    /// One line of JSON. Every field is a plain value or string, which
    /// serde_json always writes, and strings are escaped.
    pub fn line(&self) -> String {
        serde_json::to_string(self).expect("messages serialize to JSON")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        State {
            power: true,
            mode: Mode::Cycle,
            color: "blue".into(),
            interval: 6.0,
            vivid: 1.0,
            palette: vec![Swatch {
                name: "blue".into(),
                hex: "#7aa2f7".into(),
            }],
            border: "#7aa2f7".into(),
            current: "#7aa2f7".into(),
            connected: true,
            devices: vec!["Fan \"<img src=x>\"\n".into()],
            problem: String::new(),
        }
    }

    #[test]
    fn wire_format_is_flat_and_tagged() {
        let line = Message::ok(state()).line();
        assert!(
            line.starts_with(r#"{"type":"reply","ok":true,"power":true,"mode":"cycle""#),
            "{line}"
        );
        assert!(!line.contains('\n'), "one message per line");
        assert!(!line.contains("\"error\""));
        let err = Message::error("unknown color 'pink'").line();
        assert_eq!(
            err,
            r#"{"type":"reply","ok":false,"error":"unknown color 'pink'"}"#
        );
        let color = Message::Color {
            current: "#000000".into(),
        }
        .line();
        assert_eq!(color, r##"{"type":"color","current":"#000000"}"##);
    }

    #[test]
    fn every_message_reads_back() {
        for m in [
            Message::State(state()),
            Message::ok(state()),
            Message::error("nope"),
            Message::Color {
                current: "#123456".into(),
            },
        ] {
            let back: Message = serde_json::from_str(&m.line()).unwrap();
            assert_eq!(back, m);
        }
    }
}
