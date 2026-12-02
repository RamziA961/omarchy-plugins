//! The long-running side of halo: draws frames to OpenRGB and answers
//! the bar panel and the CLI over a Unix socket, as `common::socket`
//! describes. What a state holds is in `protocol`.

use crate::color::Rgb;
use crate::config;
use crate::engine::{Command, Engine};
use crate::openrgb::{self, Client, Target};
use crate::protocol::{Message, State, Swatch};
use crate::settings;
use crate::theme::{self, Theme};
use common::socket::{self, Server, unix_now};
use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Smooth to the eye; the test on real hardware held this rate easily.
const FRAME: Duration = Duration::from_millis(33);
/// How long to sleep between checks when nothing is moving.
const IDLE: Duration = Duration::from_millis(500);
const THEME_CHECK: Duration = Duration::from_secs(1);
/// Asking Hyprland means starting a process, so it's asked less often than
/// the theme file is read. A theme switch triggers it at once anyway.
const BORDER_CHECK: Duration = Duration::from_secs(5);
const RECONNECT: Duration = Duration::from_secs(2);
/// Time lost to the monotonic clock beyond this means the machine slept.
/// Well above a loop's longest stall, well below any real sleep.
const SLEPT: f64 = 5.0;
/// The service `bin/install` sets up to run OpenRGB's server.
const OPENRGB_SERVICE: &str = "halo-openrgb.service";
/// Often enough for the bar icon to follow the fade with its own easing.
const COLOR_PUSH: Duration = Duration::from_millis(200);
/// The state goes out at least this often, changed or not: the steady beat
/// is how the panel tells a quiet daemon from a stuck one.
const HEARTBEAT: Duration = Duration::from_secs(1);

pub fn socket_path() -> PathBuf {
    common::paths::runtime_file("halo.sock")
}

/// The connection to OpenRGB and what it was last sent.
struct Hardware {
    addr: String,
    /// LEDs for a header OpenRGB reports as having none.
    leds: u32,
    client: Option<Client>,
    targets: Vec<Target>,
    sent: Option<Rgb>,
    retry_at: Instant,
    problem: String,
}

impl Hardware {
    fn new(addr: String, leds: u32) -> Self {
        Hardware {
            addr,
            leds,
            client: None,
            targets: Vec::new(),
            sent: None,
            retry_at: Instant::now(),
            problem: String::new(),
        }
    }

    /// Connects when it's time to try again. Returns whether anything the
    /// panel shows (connected, devices, problem) changed.
    fn ensure(&mut self) -> bool {
        if self.client.is_some() || Instant::now() < self.retry_at {
            return false;
        }
        let before = (self.problem.clone(), self.targets.clone());
        match Client::connect(&self.addr).and_then(|mut c| c.prepare(self.leds).map(|t| (c, t))) {
            Ok((client, targets)) => {
                self.client = Some(client);
                self.use_targets(targets);
            }
            Err(e) => self.fail(&e),
        }
        (self.problem.clone(), self.targets.clone()) != before
    }

    /// OpenRGB starts listening before it has finished finding devices, so
    /// an early connection can see none; it announces them when it's done,
    /// and the rescan lands here too.
    fn use_targets(&mut self, targets: Vec<Target>) {
        self.problem = if targets.is_empty() {
            "OpenRGB found no fan lights: no motherboard header, cooler or LED strip.".into()
        } else {
            String::new()
        };
        self.targets = targets;
        self.sent = None;
    }

    /// Suspend or hibernate resets the lighting controllers, but OpenRGB
    /// keeps writing to the ones it opened before, without an error, and
    /// the fans stay dark. Restarting its server makes it find them again.
    /// A server halo didn't start is left alone; it's only reconnected.
    fn woke(&mut self, own_server: bool) {
        eprintln!("halo: woke from sleep; reconnecting to OpenRGB");
        if own_server {
            let restarted = std::process::Command::new("systemctl")
                .args(["--user", "--no-block", "restart", OPENRGB_SERVICE])
                .status();
            if !matches!(restarted, Ok(s) if s.success()) {
                eprintln!("halo: couldn't restart {OPENRGB_SERVICE}");
            }
        }
        self.client = None;
        self.targets.clear();
        self.retry_at = Instant::now() + RECONNECT;
        self.problem = "Waking the fan lights after sleep…".into();
    }

    fn fail(&mut self, e: &io::Error) {
        self.client = None;
        self.targets.clear();
        self.retry_at = Instant::now() + RECONNECT;
        self.problem = match e.kind() {
            // Only halo's own server is one its service can start.
            ErrorKind::ConnectionRefused | ErrorKind::NotFound
                if self.addr == openrgb::DEFAULT_ADDR =>
            {
                format!(
                    "Can't reach OpenRGB's server at {}. Start it with: systemctl --user start halo-openrgb",
                    self.addr
                )
            }
            ErrorKind::ConnectionRefused | ErrorKind::NotFound => format!(
                "Can't reach OpenRGB's server at {}, set as `openrgb` in ~/.config/halo/halo.toml",
                self.addr
            ),
            _ => format!("Lost OpenRGB: {e}"),
        };
    }

    /// Sends a color unless it's the one already showing. Returns whether
    /// the connection state changed.
    fn show(&mut self, color: Rgb) -> bool {
        let Some(client) = self.client.as_mut() else {
            return false;
        };
        // A device came or went; size and pick targets afresh.
        let rescanned = match client.poll() {
            Ok(true) => Some(client.prepare(self.leds)),
            Ok(false) => None,
            Err(e) => Some(Err(e)),
        };
        let mut changed = false;
        match rescanned {
            Some(Ok(targets)) => {
                let before = (self.problem.clone(), self.targets.clone());
                self.use_targets(targets);
                changed = (self.problem.clone(), self.targets.clone()) != before;
            }
            Some(Err(e)) => {
                self.fail(&e);
                return true;
            }
            None => {}
        }
        let Some(client) = self.client.as_mut() else {
            return changed;
        };
        let result = (|| {
            if self.sent != Some(color) {
                for t in &self.targets {
                    client.update_leds(t.index, color, t.leds)?;
                }
                self.sent = Some(color);
            }
            Ok::<(), io::Error>(())
        })();
        match result {
            Ok(()) => changed,
            Err(e) => {
                self.fail(&e);
                true
            }
        }
    }
}

fn state(engine: &Engine, theme: &Theme, current: Rgb, hw: &Hardware, vivid: f64) -> State {
    let s = &engine.settings;
    State {
        power: s.power,
        mode: s.mode,
        color: s.color.clone(),
        interval: s.interval,
        vivid,
        palette: theme
            .palette
            .iter()
            .map(|(name, c)| Swatch {
                name: name.clone(),
                hex: c.hex(),
            })
            .collect(),
        border: theme.border.hex(),
        current: current.hex(),
        connected: hw.client.is_some(),
        devices: hw.targets.iter().map(|t| t.name.clone()).collect(),
        problem: hw.problem.clone(),
        read_at: unix_now(),
    }
}

/// Reads the theme file each time and keeps the last border Hyprland gave,
/// so most checks cost one small file read.
struct ThemeWatch {
    path: PathBuf,
    text: String,
    border_at: Instant,
    theme: Theme,
}

impl ThemeWatch {
    fn new(path: PathBuf) -> Self {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let (palette, accent) = theme::parse_colors(&text);
        let border = theme::hyprland_border().unwrap_or(accent);
        ThemeWatch {
            path,
            text,
            border_at: Instant::now(),
            theme: Theme { palette, border },
        }
    }

    /// Returns whether the palette or border changed.
    fn check(&mut self) -> bool {
        let text = std::fs::read_to_string(&self.path).unwrap_or_default();
        let file_changed = text != self.text;
        if !file_changed && self.border_at.elapsed() < BORDER_CHECK {
            return false;
        }
        self.text = text;
        let (palette, accent) = theme::parse_colors(&self.text);
        let border = theme::hyprland_border().unwrap_or(accent);
        self.border_at = Instant::now();
        let fresh = Theme { palette, border };
        let changed = fresh != self.theme;
        self.theme = fresh;
        changed
    }
}

/// Notices sleep by comparing two clocks: `/proc/uptime` keeps counting
/// while the machine sleeps, the monotonic clock behind `Instant` doesn't.
struct SleepWatch {
    uptime: Option<f64>,
    at: Instant,
}

impl SleepWatch {
    fn new() -> Self {
        SleepWatch {
            uptime: uptime(),
            at: Instant::now(),
        }
    }

    /// Returns whether the machine slept since the last check.
    fn check(&mut self) -> bool {
        let (before, at) = (self.uptime, self.at);
        self.uptime = uptime();
        self.at = Instant::now();
        match (before, self.uptime) {
            (Some(a), Some(b)) => slept(b - a, self.at.duration_since(at).as_secs_f64()),
            _ => false,
        }
    }
}

fn uptime() -> Option<f64> {
    let text = std::fs::read_to_string("/proc/uptime").ok()?;
    text.split_whitespace().next()?.parse().ok()
}

/// Whether the clock that counts sleep ran ahead of the one that doesn't.
fn slept(with_sleep: f64, awake: f64) -> bool {
    with_sleep - awake > SLEPT
}

pub fn run() -> io::Result<()> {
    let path = socket_path();
    let listener = socket::bind(&path, "halo")?;
    let settings_path = settings::path();
    let config_path = config::path();
    let mut config_text = std::fs::read_to_string(&config_path).ok();
    let mut config = config::from_text(config_text.as_deref(), &config_path);

    let start = Instant::now();
    let now = || start.elapsed().as_secs_f64();
    let mut watch = ThemeWatch::new(common::theme::path());
    let mut engine = Engine::new(settings::load(&settings_path), &watch.theme, now());
    let mut hw = Hardware::new(config.openrgb.clone(), config.leds);
    let mut current = engine.output(&watch.theme, now());
    let mut theme_at = Instant::now();
    let mut pushed_color = current;
    let mut color_at = Instant::now();
    let mut sleep = SleepWatch::new();
    // The first clients get this; the beat keeps it fresh.
    let (server, commands) = Server::start(
        listener,
        Message::State(state(&engine, &watch.theme, current, &hw, config.vivid)).line(),
    );
    let mut published = Instant::now();
    eprintln!("halo: listening on {}", path.display());

    loop {
        let mut dirty = false;
        if sleep.check() {
            hw.woke(config.own_server());
            dirty = true;
        }
        dirty |= hw.ensure();
        if dirty && !hw.problem.is_empty() {
            eprintln!("halo: {}", hw.problem);
        }

        // Wait for a command, but never longer than the next frame needs.
        let wait = if engine.animating(now()) { FRAME } else { IDLE };
        if let Some(socket::Command { client, line }) = next_command(&commands, wait) {
            let reply = match line.as_str() {
                "status" => Ok(()),
                _ => Command::parse(&line).map(|cmd| {
                    if engine.apply(cmd, &watch.theme, now()) {
                        if let Err(e) = settings::save(&settings_path, &engine.settings) {
                            eprintln!("halo: couldn't save settings: {e}");
                        }
                        dirty = true;
                    }
                }),
            };
            current = engine.output(&watch.theme, now());
            let text = match reply {
                Ok(()) => Message::ok(state(&engine, &watch.theme, current, &hw, config.vivid)),
                Err(e) => Message::error(e),
            }
            .line();
            server.reply(client, &text);
        }

        if theme_at.elapsed() >= THEME_CHECK {
            theme_at = Instant::now();
            if watch.check() {
                engine.retheme(now());
                dirty = true;
            }
            // Parsed again only when the file changes, so a broken config
            // warns once rather than every second.
            let text = std::fs::read_to_string(&config_path).ok();
            if text != config_text {
                let fresh = config::from_text(text.as_deref(), &config_path);
                config_text = text;
                // A new server or LED count means connecting and sizing the
                // headers afresh.
                if (&fresh.openrgb, fresh.leds) != (&config.openrgb, config.leds) {
                    eprintln!(
                        "halo: config changed; reconnecting to OpenRGB at {}",
                        fresh.openrgb
                    );
                    hw = Hardware::new(fresh.openrgb.clone(), fresh.leds);
                }
                config = fresh;
                dirty = true;
            }
        }

        let t = now();
        current = engine.output(&watch.theme, t);
        let led = engine.led_output(&watch.theme, t, config.vivid);
        dirty |= hw.show(led);

        if dirty || published.elapsed() >= HEARTBEAT {
            let text =
                Message::State(state(&engine, &watch.theme, current, &hw, config.vivid)).line();
            server.publish(text);
            published = Instant::now();
            pushed_color = current;
        } else if current != pushed_color && color_at.elapsed() >= COLOR_PUSH {
            color_at = Instant::now();
            pushed_color = current;
            let text = Message::Color {
                current: current.hex(),
            }
            .line();
            server.broadcast(&text);
        }
    }
}

fn next_command(commands: &Receiver<socket::Command>, wait: Duration) -> Option<socket::Command> {
    match commands.recv_timeout(wait) {
        Ok(c) => Some(c),
        Err(RecvTimeoutError::Timeout) => None,
        // The server holds a sender for as long as the socket lives.
        Err(RecvTimeoutError::Disconnected) => panic!("halo: socket listener stopped"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gap_between_the_clocks_means_the_machine_slept() {
        assert!(!slept(0.5, 0.5), "an ordinary loop");
        assert!(!slept(3.0, 0.5), "a short stall isn't sleep");
        assert!(slept(3600.0, 0.5), "an hour asleep");
    }

    #[test]
    fn uptime_reads_from_proc() {
        assert!(uptime().is_some_and(|u| u > 0.0));
    }
}
