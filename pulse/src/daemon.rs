//! The long-running side of pulse: takes a reading once a second and sends
//! it to the bar panel and the CLI over a Unix socket, as
//! `common::socket` describes. What a state holds is in `protocol`.
//!
//! Running all the time is what lets the panel show the last two minutes
//! as soon as it opens.

use crate::config;
use crate::protocol::{Message, State};
use crate::sampler::{Sampler, Sources};
use common::socket::{self, Command, Reply, Server};
use common::theme::Heat;
use std::io;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

/// Often enough for the bar to follow a spike, rarely enough that reading
/// a few hundred small files costs nothing to speak of.
pub const TICK: Duration = Duration::from_secs(1);

pub fn socket_path() -> PathBuf {
    common::paths::runtime_file("pulse.sock")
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
    let path = socket_path();
    let listener = socket::bind(&path, "pulse")?;
    eprintln!("pulse: listening on {}", path.display());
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
    let mut latest = sampler.read(&config, Heat::load(&files.theme));
    let (server, commands) = Server::start(listener, Message::State(latest.clone()).line());
    let mut next = Instant::now() + tick;
    loop {
        match commands.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(c) => {
                answer(&server, &c, &latest);
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {}
            // The server holds a sender for as long as the socket lives.
            Err(RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other("the socket listener stopped"));
            }
        }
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
        latest = sampler.read(&config, Heat::load(&files.theme));
        server.publish(Message::State(latest.clone()).line());
    }
}

/// pulse only reports, so its one command is `status`.
fn answer(server: &Server, c: &Command, latest: &State) {
    let reply = match c.line.as_str() {
        "status" => Reply::ok(latest.clone()),
        other => Reply::error(format!(
            "unknown command '{other}'; pulse takes only status"
        )),
    };
    server.reply(c.client, &Message::Reply(reply).line());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixStream;

    #[test]
    fn sends_a_state_on_connect_then_after_every_reading() {
        let dir = TempDir::new("daemon");
        let sources = crate::sampler::tests::machine(&dir);
        dir.put("pulse.toml", "busy = 60");
        dir.put("colors.toml", "red = \"#ff0000\"");

        let socket = dir.path("pulse.sock");
        let listener = socket::bind(&socket, "pulse").unwrap();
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
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Message::State(state) = serde_json::from_str(&line).unwrap() {
                    return state;
                }
            }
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

        // `status` answers with the state; anything else is refused.
        let (_, state) = socket::request::<State>(&socket, "pulse", "status").unwrap();
        assert_eq!(state.gpus.len(), 1);
        let e = socket::request::<State>(&socket, "pulse", "dance").unwrap_err();
        assert!(e.contains("unknown command 'dance'"), "{e}");
    }
}
