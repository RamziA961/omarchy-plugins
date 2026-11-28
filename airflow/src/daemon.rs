//! The long-running side of airflow: reads the sensors once a second,
//! drives the fans the config lets it, and sends what it reads to the bar
//! panel and the CLI over a Unix socket. It takes one command back,
//! `profile <name>`. What goes over the socket is described in `protocol`.

use crate::config::{self, Config};
use crate::control::Profile;
use crate::controller::Controller;
use crate::hwmon;
use crate::protocol::{Message, State};
use crate::settings::{self, Settings};
use crate::theme;
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Often enough for the bar to follow a load spike, rarely enough that
/// reading a few dozen small files costs nothing.
pub const TICK: Duration = Duration::from_secs(1);
/// A client that stops reading must not hold up everyone else.
const WRITE_TIMEOUT: Duration = Duration::from_millis(200);
/// Longer than any command.
const MAX_LINE: u64 = 256;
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
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        Some(dir) => Path::new(&dir).join("airflow.sock"),
        None => std::env::temp_dir().join(format!("airflow-{}.sock", home_owner_uid())),
    }
}

/// The real uid would need libc; the owner of $HOME is the same person and
/// needs only std.
fn home_owner_uid() -> u32 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(std::env::var_os("HOME").unwrap_or_default())
        .map(|m| m.uid())
        .unwrap_or(0)
}

/// Binds the socket, refusing to start a second daemon. A socket file left
/// by one that crashed is taken over.
pub fn bind(path: &Path) -> io::Result<UnixListener> {
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            return Err(io::Error::new(
                ErrorKind::AddrInUse,
                "airflow is already running",
            ));
        }
        std::fs::remove_file(path)?;
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// The connected clients and the last state sent, which each new client
/// gets the moment it connects.
struct Hub {
    latest: String,
    clients: Vec<(u64, UnixStream)>,
}

/// A line a client sent, with the client's number for the reply.
struct Command(u64, String);

pub fn run() -> io::Result<()> {
    let socket = socket_path();
    let listener = bind(&socket)?;
    eprintln!("airflow: listening on {}", socket.display());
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
            theme: theme::path(),
            settings: settings::path(),
        }
    }

    /// Reads the sensors and the theme now. The config is passed in, since
    /// the daemon keeps one and parses it only when the file changes.
    pub fn read_state(&self, config: &Config) -> State {
        State::new(
            &hwmon::read_all(&self.hwmon),
            config,
            theme::load(&self.theme),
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
    let hub = Arc::new(Mutex::new(Hub {
        latest: reading(sources, &config, &settings, &mut controller),
        clients: Vec::new(),
    }));
    let (commands_tx, commands) = mpsc::channel();
    {
        let hub = hub.clone();
        std::thread::spawn(move || accept_loop(listener, hub, commands_tx));
    }
    let mut next_reading = Instant::now() + tick;
    let mut sleep = SleepWatch::new();
    loop {
        let wait = next_reading.saturating_duration_since(Instant::now());
        match commands.recv_timeout(wait) {
            Ok(Command(id, line)) => {
                let (reply, changed) = command(&line, &mut settings, &sources.settings);
                send_to(&hub, id, &reply.line());
                // A new profile shows, and reaches the fans, at once.
                if !changed {
                    continue;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            // The accept thread holds a sender for as long as the socket lives.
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
        let line = reading(sources, &config, &settings, &mut controller);
        let mut hub = hub.lock().unwrap();
        hub.clients.retain_mut(|(_, c)| send_line(c, &line));
        hub.latest = line;
    }
}

/// One reading: the sensors, then the fans driven by them.
fn reading(
    sources: &Sources,
    config: &Config,
    settings: &Settings,
    controller: &mut Controller,
) -> String {
    let mut state = sources.read_state(config);
    state.control = Some(controller.step(&config.control, settings.profile, state.cpu, state.gpu));
    Message::State(state).line()
}

/// Carries out one command, `profile <name>`, and says whether anything
/// changed.
fn command(line: &str, settings: &mut Settings, path: &Path) -> (Message, bool) {
    let words: Vec<&str> = line.split_whitespace().collect();
    match words.as_slice() {
        ["profile", name] => match Profile::parse(name) {
            Some(profile) => {
                let changed = settings.profile != profile;
                settings.profile = profile;
                if changed && let Err(e) = settings::save(path, settings) {
                    eprintln!("airflow: couldn't save the profile: {e}");
                }
                (Message::ok(), changed)
            }
            None => (
                Message::error(format!(
                    "unknown profile '{name}'; use bios, quiet, balanced, performance or full"
                )),
                false,
            ),
        },
        _ => (Message::error(format!("unknown command '{line}'")), false),
    }
}

fn accept_loop(listener: UnixListener, hub: Arc<Mutex<Hub>>, commands: Sender<Command>) {
    let mut next_id = 0u64;
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
        let Ok(reader) = stream.try_clone() else {
            continue;
        };
        next_id += 1;
        let id = next_id;
        let mut hub = hub.lock().unwrap();
        let latest = hub.latest.clone();
        if send_line(&mut stream, &latest) {
            hub.clients.push((id, stream));
            let commands = commands.clone();
            std::thread::spawn(move || read_loop(id, reader, commands));
        }
    }
}

/// Passes each line a client sends on. A client sending more than any
/// command needs is cut off.
fn read_loop(id: u64, stream: UnixStream, commands: Sender<Command>) {
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = Vec::new();
        match (&mut reader).take(MAX_LINE).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) if !line.ends_with(b"\n") && line.len() as u64 >= MAX_LINE => return,
            Ok(_) => {
                let text = String::from_utf8_lossy(&line).trim().to_string();
                if !text.is_empty() && commands.send(Command(id, text)).is_err() {
                    return;
                }
            }
        }
    }
}

fn send_to(hub: &Arc<Mutex<Hub>>, id: u64, text: &str) {
    hub.lock()
        .unwrap()
        .clients
        .retain_mut(|(cid, c)| *cid != id || send_line(c, text));
}

/// A client that has gone, or can't keep up, fails here and is dropped.
fn send_line(stream: &mut UnixStream, text: &str) -> bool {
    stream
        .write_all(text.as_bytes())
        .and_then(|_| stream.write_all(b"\n"))
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};

    #[test]
    fn a_gap_between_the_clocks_means_the_machine_slept() {
        assert!(!slept(0.5, 0.5), "an ordinary reading");
        assert!(!slept(3.0, 0.5), "a short stall isn't sleep");
        assert!(slept(3600.0, 0.5), "an hour asleep");
        assert!(uptime().is_some_and(|u| u > 0.0), "/proc/uptime reads");
    }

    #[test]
    fn sends_the_state_on_connect_then_after_every_reading() {
        let dir = std::env::temp_dir().join(format!("airflow-daemon-test-{}", std::process::id()));
        let chip = dir.join("sys/hwmon3");
        std::fs::create_dir_all(&chip).unwrap();
        std::fs::write(chip.join("name"), "k10temp\n").unwrap();
        std::fs::write(chip.join("temp1_label"), "Tctl\n").unwrap();
        std::fs::write(chip.join("temp1_input"), "40000\n").unwrap();
        std::fs::write(dir.join("airflow.toml"), "warm = 60\n").unwrap();
        std::fs::write(dir.join("colors.toml"), "red = \"#ff0000\"\n").unwrap();

        let socket = dir.join("airflow.sock");
        let listener = bind(&socket).unwrap();
        assert!(bind(&socket).is_err(), "a second daemon is refused");
        let sources = Sources {
            hwmon: dir.join("sys"),
            config: dir.join("airflow.toml"),
            theme: dir.join("colors.toml"),
            settings: dir.join("state/settings.toml"),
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

        std::fs::write(chip.join("temp1_input"), "71500\n").unwrap();
        assert_eq!(next().cpu, Some(71.5));

        // No fan chip and no [control] table: airflow only reads.
        let control = next().control.unwrap();
        assert_eq!(
            (control.mode, control.profile),
            (config::Mode::Off, Profile::Bios)
        );
        drop(next);

        // A profile is answered, saved, and shows in the next state.
        let mut reply = || loop {
            if let Message::Reply { ok, error } = read_message() {
                return (ok, error);
            }
        };
        writeln!(writer, "profile quiet").unwrap();
        assert_eq!(reply(), (true, None));
        writeln!(writer, "profile loud").unwrap();
        let (ok, error) = reply();
        assert!(!ok && error.unwrap().contains("unknown profile"));
        writeln!(writer, "dance").unwrap();
        assert!(!reply().0);
        let saved = settings::load(&dir.join("state/settings.toml"));
        assert_eq!(saved.profile, Profile::Quiet);

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
