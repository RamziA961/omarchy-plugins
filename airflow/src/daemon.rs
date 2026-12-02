//! The long-running side of airflow: reads the sensors once a second,
//! drives the fans the config lets it, and sends what it reads to the bar
//! panel and the CLI over a Unix socket, as `common::socket` describes. It
//! takes commands back: `profile <name>`, and `status`. What a state holds
//! is in `protocol`.

use crate::config::{self, Config};
use crate::control::Profile;
use crate::controller::Controller;
use crate::hwmon;
use crate::protocol::{Message, State};
use crate::settings::{self, Settings};
use common::socket::{self, Reply, Server};
use common::theme::Heat;
use std::io;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

/// Often enough for the bar to follow a load spike, rarely enough that
/// reading a few dozen small files costs nothing.
pub const TICK: Duration = Duration::from_secs(1);
/// Time lost to the monotonic clock beyond this means the machine slept.
/// Well above a reading's longest stall, well below any real sleep.
const SLEPT: f64 = 5.0;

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

    /// Whether the machine slept since the last check.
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

pub fn socket_path() -> PathBuf {
    common::paths::runtime_file("airflow.sock")
}

pub fn run() -> io::Result<()> {
    let path = socket_path();
    let listener = socket::bind(&path, "airflow")?;
    eprintln!("airflow: listening on {}", path.display());
    serve(listener, &Sources::system(), TICK)
}

/// Where the daemon reads from and keeps its settings. Tests point these
/// at files of their own.
pub struct Sources {
    pub hwmon: PathBuf,
    pub config: PathBuf,
    pub theme: PathBuf,
    pub settings: PathBuf,
}

impl Sources {
    pub fn system() -> Sources {
        Sources {
            hwmon: PathBuf::from(hwmon::ROOT),
            config: config::path(),
            theme: common::theme::path(),
            settings: settings::path(),
        }
    }

    /// Reads the sensors and the theme now. The config is passed in, since
    /// the daemon keeps one and parses it only when the file changes.
    pub fn read_state(&self, config: &Config) -> State {
        State::new(
            &hwmon::read_all(&self.hwmon),
            config,
            Heat::load(&self.theme),
        )
    }
}

/// Reads the sources every `tick`, drives the fans, and serves what it
/// finds on `listener`. Split from `run` so tests can point it at a fake
/// sysfs and socket.
pub fn serve(listener: UnixListener, sources: &Sources, tick: Duration) -> io::Result<()> {
    let mut config_text = std::fs::read_to_string(&sources.config).ok();
    let mut config = config::from_text(config_text.as_deref(), &sources.config);
    let mut settings = settings::load(&sources.settings);
    let mut controller = Controller::new(sources.hwmon.clone());
    // Read once before accepting anyone, so no client sees an empty state.
    let mut latest = reading(sources, &config, &settings, &mut controller);
    let (server, commands) = Server::start(listener, Message::State(latest.clone()).line());
    let mut next_reading = Instant::now() + tick;
    let mut sleep = SleepWatch::new();
    loop {
        // Who asked for a new profile, to answer once it's in place.
        let mut asked = None;
        let wait = next_reading.saturating_duration_since(Instant::now());
        match commands.recv_timeout(wait) {
            Ok(c) => match command(&c.line, &mut settings, &sources.settings) {
                Err(e) => {
                    server.reply(c.client, &Message::Reply(Reply::error(e)).line());
                    continue;
                }
                Ok(false) => {
                    server.reply(c.client, &Message::Reply(Reply::ok(latest.clone())).line());
                    continue;
                }
                // A new profile shows, and reaches the fans, at once.
                Ok(true) => asked = Some(c.client),
            },
            Err(RecvTimeoutError::Timeout) => {}
            // The server holds a sender for as long as the socket lives.
            Err(RecvTimeoutError::Disconnected) => {
                controller.let_go();
                return Err(io::Error::other("the socket listener stopped"));
            }
        }
        next_reading = Instant::now() + tick;
        if sleep.check() {
            controller.woke();
        }
        // Parsed again only when it changes, so a broken config warns once
        // rather than every second.
        let text = std::fs::read_to_string(&sources.config).ok();
        if text != config_text {
            config = config::from_text(text.as_deref(), &sources.config);
            config_text = text;
        }
        // Sent every time, changed or not: the steady beat is how clients
        // tell a quiet machine from a stuck daemon.
        latest = reading(sources, &config, &settings, &mut controller);
        server.publish(Message::State(latest.clone()).line());
        if let Some(client) = asked {
            server.reply(client, &Message::Reply(Reply::ok(latest.clone())).line());
        }
    }
}

/// One reading: the sensors, then the fans driven by them.
fn reading(
    sources: &Sources,
    config: &Config,
    settings: &Settings,
    controller: &mut Controller,
) -> State {
    let mut state = sources.read_state(config);
    state.control = Some(controller.step(&config.control, settings.profile, state.cpu, state.gpu));
    state
}

/// Carries out one command, `profile <name>` or `status`, and says whether
/// anything changed; an error says what was wrong.
fn command(line: &str, settings: &mut Settings, path: &Path) -> Result<bool, String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    match words.as_slice() {
        ["status"] => Ok(false),
        ["profile", name] => match Profile::parse(name) {
            Some(profile) => {
                let changed = settings.profile != profile;
                settings.profile = profile;
                if changed && let Err(e) = settings::save(path, settings) {
                    eprintln!("airflow: couldn't save the profile: {e}");
                }
                Ok(changed)
            }
            None => {
                let names: Vec<&str> = Profile::ALL.iter().map(|p| p.name()).collect();
                Err(format!(
                    "unknown profile '{name}'; use one of {}",
                    names.join(", ")
                ))
            }
        },
        _ => Err(format!("unknown command '{line}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    #[test]
    fn a_gap_between_the_clocks_means_the_machine_slept() {
        assert!(!slept(0.5, 0.5), "an ordinary reading");
        assert!(!slept(3.0, 0.5), "a short stall isn't sleep");
        assert!(slept(3600.0, 0.5), "an hour asleep");
        assert!(uptime().is_some_and(|u| u > 0.0), "/proc/uptime reads");
    }

    #[test]
    fn sends_the_state_on_connect_then_after_every_reading() {
        let dir = crate::testing::TempDir::new("daemon");
        dir.files(
            "sys/hwmon3",
            &[
                ("name", "k10temp"),
                ("temp1_label", "Tctl"),
                ("temp1_input", "40000"),
            ],
        );
        dir.put("airflow.toml", "warm = 60");
        dir.put("colors.toml", "red = \"#ff0000\"");

        let socket = dir.path("airflow.sock");
        let listener = socket::bind(&socket, "airflow").unwrap();
        let sources = Sources {
            hwmon: dir.path("sys"),
            config: dir.path("airflow.toml"),
            theme: dir.path("colors.toml"),
            settings: dir.path("state/settings.toml"),
        };
        std::thread::spawn(move || serve(listener, &sources, Duration::from_millis(20)));

        let stream = UnixStream::connect(&socket).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut writer = stream.try_clone().unwrap();
        let mut reader = BufReader::new(stream);
        let mut read_message = move || {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            serde_json::from_str::<Message>(&line).unwrap()
        };
        let mut next = || loop {
            if let Message::State(state) = read_message() {
                return state;
            }
        };

        let first = next();
        assert_eq!(first.cpu, Some(40.0));
        assert_eq!((first.warm, first.hot), (60.0, config::DEFAULT_HOT));
        assert_eq!(first.theme.red, "#ff0000");
        let again = next();
        assert_eq!(
            again.groups, first.groups,
            "unchanged readings still arrive"
        );
        assert!(again.read_at >= first.read_at);

        dir.put("sys/hwmon3/temp1_input", "71500");
        assert_eq!(next().cpu, Some(71.5));

        // No fan chip and no [control] table: airflow only reads.
        let control = next().control.unwrap();
        assert_eq!(
            (control.mode, control.profile),
            (config::Mode::Off, Profile::Bios)
        );
        drop(next);

        // A profile is answered with the state it left, and saved.
        let mut reply = || loop {
            if let Message::Reply(r) = read_message() {
                return r;
            }
        };
        writeln!(writer, "profile quiet").unwrap();
        let r = reply();
        assert!(r.ok && r.error.is_none());
        assert_eq!(r.state.unwrap().control.unwrap().profile, Profile::Quiet);
        writeln!(writer, "status").unwrap();
        assert_eq!(
            reply().state.unwrap().control.unwrap().profile,
            Profile::Quiet
        );
        writeln!(writer, "profile loud").unwrap();
        let r = reply();
        assert!(!r.ok && r.error.unwrap().contains("unknown profile"));
        assert!(r.state.is_none());
        writeln!(writer, "dance").unwrap();
        assert!(!reply().ok);
        let saved = settings::load(&dir.path("state/settings.toml"));
        assert_eq!(saved.profile, Profile::Quiet);
    }
}
