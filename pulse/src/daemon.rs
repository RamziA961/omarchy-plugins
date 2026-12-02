//! The long-running side of pulse: takes a reading once a second and sends
//! it to the bar panel and the CLI over a Unix socket. What goes over the
//! socket is described in `protocol`. Clients only listen.
//!
//! Running all the time is what lets the panel show the last two minutes
//! as soon as it opens.

use crate::config::{self, Config};
use crate::protocol::Message;
use crate::sampler::{Sampler, Sources};
use common::theme::Heat;
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Often enough for the bar to follow a spike, rarely enough that reading
/// a few hundred small files costs nothing to speak of.
pub const TICK: Duration = Duration::from_secs(1);
/// A client that stops reading must not hold up everyone else.
const WRITE_TIMEOUT: Duration = Duration::from_millis(200);

pub fn socket_path() -> PathBuf {
    common::paths::runtime_file("pulse.sock")
}

/// Binds the socket, refusing to start a second daemon. A socket file left
/// by one that crashed is taken over.
pub fn bind(path: &Path) -> io::Result<UnixListener> {
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            return Err(io::Error::new(
                ErrorKind::AddrInUse,
                "pulse is already running",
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

/// Where the config and theme are. Tests point these at files of their own.
pub struct Files {
    pub config: PathBuf,
    pub theme: PathBuf,
}

impl Files {
    pub fn system() -> Files {
        Files {
            config: config::path(),
            theme: common::theme::path(),
        }
    }
}

pub fn run() -> io::Result<()> {
    let socket = socket_path();
    let listener = bind(&socket)?;
    eprintln!("pulse: listening on {}", socket.display());
    serve(listener, Sources::system(), &Files::system(), TICK)
}

/// Reads every `tick` and serves what it finds on `listener`. Split from
/// `run` so tests can point it at a fake `/proc` and socket.
pub fn serve(
    listener: UnixListener,
    sources: Sources,
    files: &Files,
    tick: Duration,
) -> io::Result<()> {
    let mut config_text = std::fs::read_to_string(&files.config).ok();
    let mut config = config::from_text(config_text.as_deref(), &files.config);
    let mut sampler = Sampler::new(sources);
    // A percentage needs two readings; take the second a moment after the
    // first, so no client ever sees a state without one.
    std::thread::sleep(tick.min(Duration::from_millis(250)));
    let hub = Arc::new(Mutex::new(Hub {
        latest: reading(&mut sampler, &config, files),
        clients: Vec::new(),
    }));
    {
        let hub = hub.clone();
        std::thread::spawn(move || accept_loop(listener, hub));
    }
    let mut next = Instant::now() + tick;
    loop {
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
        next += tick;
        // After a stall or sleep, start the beat again from now rather than
        // catching up with a burst of readings.
        if next < Instant::now() {
            next = Instant::now() + tick;
        }
        // Parsed again only when it changes, so a broken config warns once
        // rather than every second.
        let text = std::fs::read_to_string(&files.config).ok();
        if text != config_text {
            config = config::from_text(text.as_deref(), &files.config);
            config_text = text;
        }
        // Sent every time, changed or not: the steady beat is how clients
        // tell a quiet machine from a stuck daemon.
        let line = reading(&mut sampler, &config, files);
        let mut hub = hub.lock().unwrap();
        hub.clients.retain_mut(|c| send_line(c, &line));
        hub.latest = line;
    }
}

fn reading(sampler: &mut Sampler, config: &Config, files: &Files) -> String {
    Message::State(sampler.read(config, Heat::load(&files.theme))).line()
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
    use crate::protocol::State;
    use crate::testing::TempDir;
    use std::io::{BufRead, BufReader};

    #[test]
    fn sends_a_state_on_connect_then_after_every_reading() {
        let dir = TempDir::new("daemon");
        let sources = crate::sampler::tests::machine(&dir);
        dir.put("pulse.toml", "busy = 60");
        dir.put("colors.toml", "red = \"#ff0000\"");

        let socket = dir.path("pulse.sock");
        let listener = bind(&socket).unwrap();
        assert!(bind(&socket).is_err(), "a second daemon is refused");
        let files = Files {
            config: dir.path("pulse.toml"),
            theme: dir.path("colors.toml"),
        };
        std::thread::spawn(move || serve(listener, sources, &files, Duration::from_millis(20)));

        let stream = UnixStream::connect(&socket).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        let mut next = move || -> State {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let Message::State(state) = serde_json::from_str(&line).unwrap();
            state
        };

        let first = next();
        assert_eq!((first.busy, first.maxed), (60.0, config::DEFAULT_MAXED));
        assert_eq!(first.theme.red, "#ff0000");
        assert_eq!(first.gpus.len(), 1);
        let again = next();
        assert!(
            again.read_at >= first.read_at,
            "unchanged readings still arrive"
        );

        dir.put("pulse.toml", "maxed = 95");
        let mut state = next();
        for _ in 0..5 {
            if state.maxed == 95.0 {
                break;
            }
            state = next();
        }
        assert_eq!(
            (state.busy, state.maxed),
            (config::DEFAULT_BUSY, 95.0),
            "the config is read again"
        );
    }
}
