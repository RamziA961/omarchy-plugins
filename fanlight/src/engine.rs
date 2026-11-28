//! What color the fans should be at any moment.
//!
//! Time comes in as seconds on a monotonic clock, passed by the caller, so
//! the whole fade can be tested by stepping a number instead of waiting.

use crate::color::{self, BLACK, Rgb};
use crate::theme::{self, Theme};
use serde::{Deserialize, Deserializer, Serialize};

pub const MIN_INTERVAL: f64 = 1.0;
pub const MAX_INTERVAL: f64 = 60.0;
pub const DEFAULT_INTERVAL: f64 = 6.0;

/// How long a change of mode, color, power or theme takes to fade in. Short
/// enough to feel like an answer to the click, long enough not to flash.
pub const TRANSITION: f64 = 0.6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Cycle,
    Fixed,
}

/// What the user chose. Power is kept apart from the mode so that turning
/// the lights back on returns to whatever they were doing before.
///
/// A setting missing from the saved file takes its default, so the file
/// can be edited by hand and grow new settings without breaking old ones.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub power: bool,
    pub mode: Mode,
    /// A theme color name, not a hex value, so a fixed color follows a
    /// theme switch the way the rest of the desktop does.
    pub color: String,
    /// Seconds each color takes to fade into the next while cycling.
    #[serde(deserialize_with = "whole_or_fraction")]
    pub interval: f64,
    /// How far colors are pushed toward full saturation on their way to the
    /// fans, from 0 (the theme's own colors) to 1 (no white at all).
    #[serde(deserialize_with = "whole_or_fraction")]
    pub vivid: f64,
}

/// Takes `8` as well as `8.0`. TOML keeps integers and floats apart, and a
/// hand edit that writes a whole number shouldn't throw the file away.
fn whole_or_fraction<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Number {
        Float(f64),
        Int(i64),
    }
    Ok(match Number::deserialize(d)? {
        Number::Float(f) => f,
        Number::Int(i) => i as f64,
    })
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            power: true,
            mode: Mode::Cycle,
            color: "blue".into(),
            interval: DEFAULT_INTERVAL,
            vivid: 1.0,
        }
    }
}

impl Settings {
    /// Puts back the default for any value out of range. serde checks
    /// types, not ranges, and a hand edit should never leave the fans dark.
    pub fn sanitized(self) -> Settings {
        let d = Settings::default();
        Settings {
            color: if theme::NAMES.contains(&self.color.as_str()) {
                self.color
            } else {
                d.color
            },
            interval: if (MIN_INTERVAL..=MAX_INTERVAL).contains(&self.interval) {
                self.interval
            } else {
                d.interval
            },
            vivid: if (0.0..=1.0).contains(&self.vivid) {
                self.vivid
            } else {
                d.vivid
            },
            ..self
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Cycle,
    Color(String),
    On,
    Off,
    Toggle,
    Interval(f64),
    Vivid(f64),
}

impl Command {
    /// Reads one command as the CLI and the bar panel send it, such as
    /// `color blue` or `interval 8`.
    pub fn parse(line: &str) -> Result<Command, String> {
        let mut words = line.split_whitespace();
        let verb = words.next().unwrap_or("");
        let arg = words.next();
        if words.next().is_some() {
            return Err(format!("too many arguments to '{verb}'"));
        }
        let none = |cmd: Command| match arg {
            None => Ok(cmd),
            Some(_) => Err(format!("'{verb}' takes no argument")),
        };
        match verb {
            "cycle" => none(Command::Cycle),
            "on" => none(Command::On),
            "off" => none(Command::Off),
            "toggle" => none(Command::Toggle),
            "color" => {
                let name = arg.ok_or(
                    "'color' needs a name: red, orange, yellow, green, cyan, blue or magenta",
                )?;
                if !theme::NAMES.contains(&name) {
                    return Err(format!(
                        "unknown color '{name}'; use one of {}",
                        theme::NAMES.join(", ")
                    ));
                }
                Ok(Command::Color(name.to_string()))
            }
            "interval" => {
                let text = arg.ok_or("'interval' needs a number of seconds")?;
                let secs: f64 = text
                    .parse()
                    .map_err(|_| format!("'{text}' isn't a number of seconds"))?;
                if !secs.is_finite() || !(MIN_INTERVAL..=MAX_INTERVAL).contains(&secs) {
                    return Err(format!(
                        "interval must be between {MIN_INTERVAL} and {MAX_INTERVAL} seconds"
                    ));
                }
                Ok(Command::Interval(secs))
            }
            "vivid" => {
                let text = arg.ok_or("'vivid' needs an amount from 0 to 1")?;
                let amount: f64 = text
                    .parse()
                    .map_err(|_| format!("'{text}' isn't a number"))?;
                if !amount.is_finite() || !(0.0..=1.0).contains(&amount) {
                    return Err("vivid must be between 0 and 1".into());
                }
                Ok(Command::Vivid(amount))
            }
            "" => Err("empty command".into()),
            _ => Err(format!("unknown command '{verb}'")),
        }
    }
}

pub struct Engine {
    pub settings: Settings,
    /// When the cycle stood at the palette's first color.
    epoch: f64,
    /// The color a running transition started from, and when it started.
    from: Rgb,
    since: f64,
    /// The last color handed out, which the next transition starts from.
    last: Rgb,
}

impl Engine {
    /// Starts from dark and fades up, so the lights don't snap on at login.
    pub fn new(settings: Settings, theme: &Theme, now: f64) -> Engine {
        let mut engine = Engine {
            settings,
            epoch: now,
            from: BLACK,
            since: now,
            last: BLACK,
        };
        engine.align_cycle(theme, now);
        engine
    }

    /// Applies a command and says whether the settings changed, so the
    /// caller knows to save them and tell the panel.
    pub fn apply(&mut self, command: Command, theme: &Theme, now: f64) -> bool {
        let before = self.settings.clone();
        match command {
            Command::Cycle => {
                if !self.settings.power || self.settings.mode != Mode::Cycle {
                    self.settings.mode = Mode::Cycle;
                    self.settings.power = true;
                    self.align_cycle(theme, now);
                }
            }
            Command::Color(name) => {
                self.settings.mode = Mode::Fixed;
                self.settings.color = name;
                self.settings.power = true;
            }
            Command::On => self.settings.power = true,
            Command::Off => self.settings.power = false,
            Command::Toggle => self.settings.power = !self.settings.power,
            Command::Interval(secs) => {
                // Keep the cycle where it is, so a new pace doesn't jump to
                // another color.
                let phase = (now - self.epoch) / self.settings.interval;
                self.settings.interval = secs;
                self.epoch = now - phase * secs;
            }
            Command::Vivid(amount) => self.settings.vivid = amount,
        }
        let changed = self.settings != before;
        // A new pace keeps the same color, so only other changes fade.
        // Vividness is a tuning knob; it shows the moment it's turned.
        if changed
            && self.settings.interval == before.interval
            && self.settings.vivid == before.vivid
        {
            self.begin(now);
        }
        changed
    }

    /// A theme switch changes every color at once; fade into the new ones.
    pub fn retheme(&mut self, now: f64) {
        self.begin(now);
    }

    /// Lines the cycle up so it starts on the color showing now, the fixed
    /// color when there is one, instead of wherever the clock happens to be.
    fn align_cycle(&mut self, theme: &Theme, now: f64) {
        let index = theme.index(&self.settings.color).unwrap_or(0);
        self.epoch = now - index as f64 * self.settings.interval;
    }

    fn begin(&mut self, now: f64) {
        self.from = self.last;
        self.since = now;
    }

    /// The color asked for, before any transition is blended in.
    pub fn target(&self, theme: &Theme, now: f64) -> Rgb {
        if !self.settings.power {
            return BLACK;
        }
        match self.settings.mode {
            Mode::Fixed => theme.color(&self.settings.color).unwrap_or(BLACK),
            Mode::Cycle => self.cycle_color(theme, now),
        }
    }

    fn cycle_color(&self, theme: &Theme, now: f64) -> Rgb {
        let n = theme.palette.len();
        if n == 0 {
            return BLACK;
        }
        let phase = ((now - self.epoch) / self.settings.interval).max(0.0);
        let step = phase.floor();
        let i = step as usize % n;
        let next = (i + 1) % n;
        theme.palette[i]
            .1
            .mix(theme.palette[next].1, color::smoothstep(phase - step))
    }

    /// The color to send now, with any transition blended in.
    pub fn output(&mut self, theme: &Theme, now: f64) -> Rgb {
        let target = self.target(theme, now);
        let progress = (now - self.since) / TRANSITION;
        self.last = if progress < 1.0 {
            self.from.mix(target, color::smoothstep(progress))
        } else {
            target
        };
        self.last
    }

    /// The color for the fans: `output` made vivid. The panel shows the
    /// theme's own colors, so only the hardware gets this.
    pub fn led_output(&mut self, theme: &Theme, now: f64) -> Rgb {
        self.output(theme, now).vivid(self.settings.vivid)
    }

    /// Whether the color is still moving, so the caller can stop drawing
    /// frames when nothing changes.
    pub fn animating(&self, now: f64) -> bool {
        (self.settings.power && self.settings.mode == Mode::Cycle) || now - self.since < TRANSITION
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme() -> Theme {
        theme::Theme {
            palette: theme::parse_colors("").0,
            border: Rgb::new(0x7a, 0xa2, 0xf7),
        }
    }

    fn color(name: &str) -> Rgb {
        theme().color(name).unwrap()
    }

    fn fixed(name: &str) -> Settings {
        Settings {
            mode: Mode::Fixed,
            color: name.into(),
            ..Settings::default()
        }
    }

    #[test]
    fn fades_up_from_dark_then_holds_a_fixed_color() {
        let t = theme();
        let mut e = Engine::new(fixed("green"), &t, 0.0);
        assert_eq!(e.output(&t, 0.0), BLACK);
        let mid = e.output(&t, TRANSITION / 2.0);
        assert!(mid != BLACK && mid != color("green"));
        assert_eq!(e.output(&t, TRANSITION), color("green"));
        assert!(!e.animating(TRANSITION + 1.0));
    }

    #[test]
    fn a_new_color_fades_from_whatever_was_showing() {
        let t = theme();
        let mut e = Engine::new(fixed("red"), &t, 0.0);
        e.output(&t, 5.0);
        assert!(e.apply(Command::Color("blue".into()), &t, 5.0));
        assert_eq!(e.output(&t, 5.0), color("red"));
        assert_eq!(e.output(&t, 5.0 + TRANSITION), color("blue"));
    }

    #[test]
    fn cycle_steps_through_the_palette_and_wraps() {
        let t = theme();
        let mut e = Engine::new(
            Settings {
                color: "red".into(),
                ..Settings::default()
            },
            &t,
            0.0,
        );
        let iv = DEFAULT_INTERVAL;
        assert_eq!(e.output(&t, iv), color("orange"));
        assert_eq!(e.output(&t, 6.0 * iv), color("magenta"));
        assert_eq!(e.output(&t, 7.0 * iv), color("red"));
        assert!(e.animating(100.0));
    }

    #[test]
    fn cycle_starts_on_the_fixed_color_instead_of_jumping() {
        let t = theme();
        let mut e = Engine::new(fixed("cyan"), &t, 0.0);
        e.output(&t, 10.0);
        e.apply(Command::Cycle, &t, 10.0);
        assert_eq!(e.target(&t, 10.0), color("cyan"));
        assert_eq!(e.target(&t, 10.0 + DEFAULT_INTERVAL), color("blue"));
    }

    #[test]
    fn a_new_interval_keeps_the_current_color() {
        let t = theme();
        let mut e = Engine::new(Settings::default(), &t, 0.0);
        let now = 13.7;
        let before = e.target(&t, now);
        assert!(e.apply(Command::Interval(20.0), &t, now));
        assert_eq!(e.target(&t, now), before);
        assert_eq!(e.output(&t, now), before);
    }

    #[test]
    fn off_fades_to_dark_and_a_color_turns_it_back_on() {
        let t = theme();
        let mut e = Engine::new(fixed("yellow"), &t, 0.0);
        e.output(&t, 2.0);
        e.apply(Command::Off, &t, 2.0);
        assert_eq!(e.output(&t, 2.0 + TRANSITION), BLACK);
        assert!(!e.animating(5.0));
        assert!(e.apply(Command::Color("red".into()), &t, 5.0));
        assert!(e.settings.power);
        assert_eq!(e.output(&t, 5.0 + TRANSITION), color("red"));
    }

    #[test]
    fn fans_get_the_vivid_color_and_the_panel_the_theme_color() {
        let t = theme();
        let mut e = Engine::new(fixed("red"), &t, 0.0);
        assert_eq!(e.output(&t, 1.0), color("red"));
        assert_eq!(e.led_output(&t, 1.0), color("red").vivid(1.0));
        e.apply(Command::Vivid(0.0), &t, 2.0);
        assert_eq!(
            e.led_output(&t, 2.0),
            color("red"),
            "no fade for a vividness change"
        );
    }

    #[test]
    fn toggle_returns_to_the_previous_mode() {
        let t = theme();
        let mut e = Engine::new(Settings::default(), &t, 0.0);
        e.apply(Command::Toggle, &t, 1.0);
        assert!(!e.settings.power);
        e.apply(Command::Toggle, &t, 2.0);
        assert!(e.settings.power && e.settings.mode == Mode::Cycle);
        assert!(!e.apply(Command::On, &t, 3.0), "already on is no change");
    }

    #[test]
    fn parses_commands_and_explains_bad_ones() {
        assert_eq!(
            Command::parse("color blue"),
            Ok(Command::Color("blue".into()))
        );
        assert_eq!(Command::parse(" interval 8.5 "), Ok(Command::Interval(8.5)));
        assert_eq!(Command::parse("cycle"), Ok(Command::Cycle));
        assert!(
            Command::parse("color pink")
                .unwrap_err()
                .contains("unknown color")
        );
        assert!(
            Command::parse("interval 0")
                .unwrap_err()
                .contains("between")
        );
        assert!(Command::parse("interval nan").is_err());
        assert!(Command::parse("off now").is_err());
        assert!(Command::parse("dance").is_err());
        assert_eq!(Command::parse("vivid 0.5"), Ok(Command::Vivid(0.5)));
        assert!(Command::parse("vivid 2").is_err());
    }
}
