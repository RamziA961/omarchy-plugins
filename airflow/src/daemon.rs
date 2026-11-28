//! The long-running side of airflow: reads the sensors once a second and
//! sends what it reads to the bar panel and the CLI over a Unix socket.
//! What goes over the socket is described in `protocol`.

use crate::config::{self, Config};
use crate::hwmon;
use crate::protocol::{Message, State};
use crate::theme;
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Often enough for the bar to follow a load spike, rarely enough that
/// reading a few dozen small files costs nothing.
pub const TICK: Duration = Duration::from_secs(1);
/// A client that stops reading must not hold up everyone else.
const WRITE_TIMEOUT: Duration = Duration::from_millis(200);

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
    clients: Vec<UnixStream>,
}

pub fn run() -> io::Result<()> {
    let socket = socket_path();
    let listener = bind(&socket)?;
    eprintln!("airflow: listening on {}", socket.display());
    serve(listener, &Sources::system(), TICK)
}

/// Where the daemon reads from. Tests point these at files of their own.
pub struct Sources {
    pub hwmon: PathBuf,
    pub config: PathBuf,
    pub theme: PathBuf,
}

impl Sources {
    pub fn system() -> Sources {
        Sources {
            hwmon: PathBuf::from(hwmon::ROOT),
            config: config::path(),
            theme: theme::path(),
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

/// Reads the sources every `tick` and serves what it finds on `listener`.
/// Split from `run` so tests can point it at a fake sysfs and socket.
pub fn serve(listener: UnixListener, sources: &Sources, tick: Duration) -> io::Result<()> {
    let mut config_text = std::fs::read_to_string(&sources.config).ok();
    let mut config = config::from_text(config_text.as_deref(), &sources.config);
    // Read once before accepting anyone, so no client sees an empty state.
    let hub = Arc::new(Mutex::new(Hub {
        latest: state_line(sources, &config),
        clients: Vec::new(),
    }));
    {
        let hub = hub.clone();
        std::thread::spawn(move || accept_loop(listener, hub));
    }
    loop {
        std::thread::sleep(tick);
        // Parsed again only when it changes, so a broken config warns once
        // rather than every second.
        let text = std::fs::read_to_string(&sources.config).ok();
        if text != config_text {
            config = config::from_text(text.as_deref(), &sources.config);
            config_text = text;
        }
        // Sent every time, changed or not: the steady beat is how clients
        // tell a quiet machine from a stuck daemon.
        let line = state_line(sources, &config);
        let mut hub = hub.lock().unwrap();
        hub.clients.retain_mut(|c| send_line(c, &line));
        hub.latest = line;
    }
}

fn state_line(sources: &Sources, config: &Config) -> String {
    Message::State(sources.read_state(config)).line()
}

fn accept_loop(listener: UnixListener, hub: Arc<Mutex<Hub>>) {
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
        let mut hub = hub.lock().unwrap();
        let latest = hub.latest.clone();
        if send_line(&mut stream, &latest) {
            hub.clients.push(stream);
        }
    }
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
        };
        std::thread::spawn(move || serve(listener, &sources, Duration::from_millis(20)));

        let stream = UnixStream::connect(&socket).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        let mut next = || {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let Message::State(state) = serde_json::from_str(&line).unwrap();
            state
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

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
