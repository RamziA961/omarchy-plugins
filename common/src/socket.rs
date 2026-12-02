//! The Unix socket each daemon serves its bar panel and CLI on, and the
//! CLI's side of it. Every plugin behaves the same way here:
//!
//! - A client gets the daemon's latest state the moment it connects.
//! - The daemon publishes its state every second and whenever anything
//!   changes, stamped with when it was read (`read_at`). The steady beat
//!   is how a client tells a quiet machine from a stuck daemon.
//! - A client may send commands, one per line. Each gets a reply, to that
//!   client only: `{"type":"reply","ok":true, ...the new state}`, or
//!   `{"type":"reply","ok":false,"error":"..."}`.
//! - A plugin may send message types of its own to everyone, such as
//!   halo's `color`.
//! - A client that leaves, stops reading, or sends a line longer than any
//!   command is dropped. One that only stops sending, as `echo status |
//!   socat - UNIX-CONNECT:...` does, still gets its replies and states; it
//!   goes when a write to it fails, within the second.
//!
//! Every message is one line of JSON. What a state holds is each plugin's
//! own business, in its `protocol` module.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Longer than any command. A client sending more is cut off.
pub const MAX_LINE: u64 = 256;
/// A client that stops reading must not hold up everyone else.
const WRITE_TIMEOUT: Duration = Duration::from_millis(200);
/// States older than this are stale: daemons publish every second, so
/// three missed beats mean one is stuck.
pub const STALE_AFTER: f64 = 3.0;
/// How long the CLI waits for an answer.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(3);

/// Wall-clock time in seconds since the Unix epoch, as `read_at` holds and
/// the panels compare. A clock that jumps only makes one state look stale,
/// and the next one is fresh again.
pub fn unix_now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// A state that says when it was read.
pub trait Stamped {
    /// Seconds since the Unix epoch.
    fn read_at(&self) -> f64;

    /// Seconds since the reading, at `now`. A reading from the future (the
    /// clock was set back) counts as fresh.
    fn age(&self, now: f64) -> f64 {
        (now - self.read_at()).max(0.0)
    }

    fn is_stale(&self, now: f64) -> bool {
        self.age(now) > STALE_AFTER
    }
}

/// The answer to a command. On success it carries the state the command
/// left, so the answer is also the result; a plugin's `Message` enum holds
/// it as its `reply` variant.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reply<S> {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(flatten)]
    pub state: Option<S>,
}

impl<S> Reply<S> {
    pub fn ok(state: S) -> Reply<S> {
        Reply {
            ok: true,
            error: None,
            state: Some(state),
        }
    }

    pub fn error(text: impl Into<String>) -> Reply<S> {
        Reply {
            ok: false,
            error: Some(text.into()),
            state: None,
        }
    }
}

/// Binds the socket, readable by this user only, refusing to start a
/// second daemon. A socket file left by one that crashed is taken over.
/// `who` is the plugin's name, for the message.
pub fn bind(path: &Path, who: &str) -> io::Result<UnixListener> {
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            return Err(io::Error::new(
                ErrorKind::AddrInUse,
                format!("{who} is already running"),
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

/// A line a client sent, and who sent it, for the reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub client: u64,
    pub line: String,
}

/// The connected clients, and the latest state, which each new client gets
/// the moment it connects.
struct Hub {
    latest: String,
    clients: Vec<(u64, UnixStream)>,
}

/// The daemon's side: accepts clients in the background and passes on what
/// they send. Cheap to clone; every clone serves the same clients.
#[derive(Clone)]
pub struct Server {
    hub: Arc<Mutex<Hub>>,
}

impl Server {
    /// Starts serving on `listener`, with `state` (a whole message line)
    /// for the first clients. Commands arrive on the receiver. It stays
    /// open for as long as the socket does, so a daemon can treat it
    /// closing as the listener having failed.
    pub fn start(listener: UnixListener, state: String) -> (Server, Receiver<Command>) {
        let server = Server {
            hub: Arc::new(Mutex::new(Hub {
                latest: state,
                clients: Vec::new(),
            })),
        };
        let (tx, rx) = mpsc::channel();
        let accepting = server.clone();
        std::thread::spawn(move || accepting.accept(listener, tx));
        (server, rx)
    }

    /// Sends a state line to everyone, and keeps it for clients still to
    /// come.
    pub fn publish(&self, state: String) {
        let mut hub = self.hub.lock().unwrap();
        hub.clients.retain_mut(|(_, c)| send_line(c, &state));
        hub.latest = state;
    }

    /// Sends a line of some other kind to everyone, such as halo's `color`.
    /// New clients don't get it.
    pub fn broadcast(&self, line: &str) {
        let mut hub = self.hub.lock().unwrap();
        hub.clients.retain_mut(|(_, c)| send_line(c, line));
    }

    /// Answers the client that sent a command.
    pub fn reply(&self, client: u64, line: &str) {
        let mut hub = self.hub.lock().unwrap();
        hub.clients
            .retain_mut(|(id, c)| *id != client || send_line(c, line));
    }

    /// How many clients are connected.
    pub fn clients(&self) -> usize {
        self.hub.lock().unwrap().clients.len()
    }

    fn accept(&self, listener: UnixListener, commands: Sender<Command>) {
        let mut next_id = 0u64;
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
            let Ok(reader) = stream.try_clone() else {
                continue;
            };
            next_id += 1;
            let id = next_id;
            let mut hub = self.hub.lock().unwrap();
            let latest = hub.latest.clone();
            if send_line(&mut stream, &latest) {
                hub.clients.push((id, stream));
                let (server, commands) = (self.clone(), commands.clone());
                std::thread::spawn(move || server.read(id, reader, commands));
            }
        }
    }

    /// Passes on each line a client sends. A client that has sent all it
    /// will is left to listen; one that breaks or sends more than any
    /// command needs is dropped.
    fn read(&self, id: u64, stream: UnixStream, commands: Sender<Command>) {
        let mut reader = BufReader::new(stream);
        loop {
            let mut line = Vec::new();
            match (&mut reader).take(MAX_LINE).read_until(b'\n', &mut line) {
                // Only its sending side closed, or all of it: the next
                // write tells which.
                Ok(0) => return,
                Err(_) => break,
                Ok(_) if !line.ends_with(b"\n") && line.len() as u64 >= MAX_LINE => break,
                Ok(_) => {
                    let text = String::from_utf8_lossy(&line).trim().to_string();
                    let command = Command {
                        client: id,
                        line: text,
                    };
                    if !command.line.is_empty() && commands.send(command).is_err() {
                        break;
                    }
                }
            }
        }
        self.hub
            .lock()
            .unwrap()
            .clients
            .retain(|(cid, _)| *cid != id);
    }
}

/// A client that has gone, or can't keep up, fails here and is dropped.
fn send_line(stream: &mut UnixStream, text: &str) -> bool {
    stream
        .write_all(text.as_bytes())
        .and_then(|_| stream.write_all(b"\n"))
        .is_ok()
}

/// Why the CLI couldn't get a state from the daemon.
#[derive(Clone, Debug, PartialEq)]
pub enum Unavailable {
    /// Nothing is listening, or it sent nothing it could read.
    NotRunning,
    /// It answered with a state this many seconds old.
    Stale(f64),
}

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Unavailable::NotRunning => write!(f, "the service isn't running"),
            Unavailable::Stale(age) => write!(f, "the service's readings are {age:.0}s old"),
        }
    }
}

/// The daemon's latest state, which it sends as soon as anyone connects,
/// as long as it's fresh.
pub fn latest<S: DeserializeOwned + Stamped>(path: &Path) -> Result<S, Unavailable> {
    let stream = UnixStream::connect(path).map_err(|_| Unavailable::NotRunning)?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|_| Unavailable::NotRunning)?;
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .map_err(|_| Unavailable::NotRunning)?;
    let state: S = parse_kind(&line, "state").ok_or(Unavailable::NotRunning)?;
    let now = unix_now();
    if state.is_stale(now) {
        return Err(Unavailable::Stale(state.age(now)));
    }
    Ok(state)
}

/// Sends one command and waits for the reply to it, skipping the states and
/// other messages every client also receives. Gives the reply's line as
/// sent, for `--json`, and the state it carries; a refusal gives its error.
/// `who` names the plugin in the messages.
pub fn request<S: DeserializeOwned>(
    path: &Path,
    who: &str,
    line: &str,
) -> Result<(String, S), String> {
    let mut stream = UnixStream::connect(path).map_err(|_| {
        format!("the {who} service isn't running. Start it with: systemctl --user start {who}")
    })?;
    stream
        .set_read_timeout(Some(ANSWER_TIMEOUT))
        .map_err(|e| e.to_string())?;
    writeln!(stream, "{line}").map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    loop {
        let mut text = String::new();
        match reader.read_line(&mut text) {
            Ok(0) => return Err(format!("the {who} service closed the connection")),
            Ok(_) => {}
            Err(_) => return Err(format!("the {who} service didn't answer")),
        }
        let Some(reply) = parse_kind::<Reply<S>>(&text, "reply") else {
            continue;
        };
        return match reply {
            Reply {
                ok: true,
                state: Some(state),
                ..
            } => Ok((text.trim().to_string(), state)),
            Reply { ok: true, .. } => Err(format!("the {who} service sent no state")),
            Reply { error, .. } => Err(error.unwrap_or_else(|| "the service refused that".into())),
        };
    }
}

/// `line` as a `T` when its `type` is `kind`. The tag itself is left for
/// the plugin's own types to ignore.
fn parse_kind<T: DeserializeOwned>(line: &str, kind: &str) -> Option<T> {
    let value: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    if value.get("type")?.as_str()? != kind {
        return None;
    }
    serde_json::from_value(value).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct State {
        n: u32,
        read_at: f64,
    }

    impl Stamped for State {
        fn read_at(&self) -> f64 {
            self.read_at
        }
    }

    fn state_line(n: u32, read_at: f64) -> String {
        format!(r#"{{"type":"state","n":{n},"read_at":{read_at}}}"#)
    }

    /// As a plugin's `protocol` wraps them.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "type", rename_all = "lowercase")]
    enum Message {
        State(State),
        Reply(Reply<State>),
    }

    fn reply_line(reply: Reply<State>) -> String {
        serde_json::to_string(&Message::Reply(reply)).unwrap()
    }

    struct Client(BufReader<UnixStream>, UnixStream);

    impl Client {
        fn connect(path: &Path) -> Client {
            let s = UnixStream::connect(path).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            Client(BufReader::new(s.try_clone().unwrap()), s)
        }

        fn next(&mut self) -> String {
            let mut line = String::new();
            self.0.read_line(&mut line).unwrap();
            line.trim().to_string()
        }

        fn send(&mut self, line: &str) {
            writeln!(self.1, "{line}").unwrap();
        }
    }

    /// Waits for the server to see `n` clients, which it learns in the
    /// background.
    fn wait_for(server: &Server, n: usize) {
        for _ in 0..500 {
            if server.clients() == n {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("expected {n} clients, have {}", server.clients());
    }

    #[test]
    fn binds_once_and_takes_over_a_crashed_daemons_socket() {
        let dir = TempDir::new("socket");
        let path = dir.path("run/x.sock");
        let listener = bind(&path, "x").unwrap();
        let e = bind(&path, "x").unwrap_err();
        assert_eq!(e.to_string(), "x is already running");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        drop(listener);
        assert!(bind(&path, "x").is_ok(), "a dead socket file is taken over");
    }

    #[test]
    fn clients_get_the_latest_state_then_every_publish() {
        let dir = TempDir::new("socket");
        let path = dir.path("x.sock");
        let (server, _commands) = Server::start(bind(&path, "x").unwrap(), state_line(1, 0.0));
        let mut a = Client::connect(&path);
        assert_eq!(a.next(), state_line(1, 0.0));
        server.publish(state_line(2, 0.0));
        assert_eq!(a.next(), state_line(2, 0.0));
        // A newcomer gets the latest, not the first; other kinds aren't kept.
        server.broadcast(r#"{"type":"color"}"#);
        let mut b = Client::connect(&path);
        assert_eq!(b.next(), state_line(2, 0.0));
        assert_eq!(a.next(), r#"{"type":"color"}"#);
    }

    #[test]
    fn commands_arrive_with_their_sender_and_replies_go_back_to_it_alone() {
        let dir = TempDir::new("socket");
        let path = dir.path("x.sock");
        let (server, commands) = Server::start(bind(&path, "x").unwrap(), state_line(1, 0.0));
        let mut a = Client::connect(&path);
        let mut b = Client::connect(&path);
        a.next();
        b.next();
        b.send("  profile quiet  ");
        let c = commands.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(c.line, "profile quiet", "trimmed");
        server.reply(c.client, "answer");
        server.publish(state_line(2, 0.0));
        assert_eq!(b.next(), "answer");
        assert_eq!(b.next(), state_line(2, 0.0));
        assert_eq!(a.next(), state_line(2, 0.0), "a never saw the answer");
    }

    #[test]
    fn clients_that_leave_or_send_too_much_are_dropped() {
        let dir = TempDir::new("socket");
        let path = dir.path("x.sock");
        let (server, commands) = Server::start(bind(&path, "x").unwrap(), state_line(1, 0.0));
        let mut a = Client::connect(&path);
        let mut b = Client::connect(&path);
        a.next();
        b.next();
        wait_for(&server, 2);
        drop(a);
        // Noticed at the next write, which the daemon's beat brings.
        std::thread::sleep(Duration::from_millis(50));
        server.publish(state_line(2, 0.0));
        wait_for(&server, 1);
        b.send(&"x".repeat(MAX_LINE as usize + 10));
        wait_for(&server, 0);
        assert!(commands.try_recv().is_err(), "the long line never arrives");
    }

    #[test]
    fn a_client_that_has_finished_sending_still_hears_back() {
        let dir = TempDir::new("socket");
        let path = dir.path("x.sock");
        let (server, commands) = Server::start(bind(&path, "x").unwrap(), state_line(1, 0.0));
        let mut a = Client::connect(&path);
        a.next();
        // `echo status | socat ...`: a command, then the sending side shut.
        a.1.write_all(b"status").unwrap();
        a.1.shutdown(std::net::Shutdown::Write).unwrap();
        let c = commands.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(c.line, "status", "a last line needs no newline");
        server.reply(c.client, "answer");
        server.publish(state_line(2, 0.0));
        assert_eq!(a.next(), "answer");
        assert_eq!(a.next(), state_line(2, 0.0));
        assert_eq!(server.clients(), 1);
    }

    #[test]
    fn the_cli_reads_the_latest_fresh_state() {
        let dir = TempDir::new("socket");
        let path = dir.path("x.sock");
        assert_eq!(latest::<State>(&path), Err(Unavailable::NotRunning));
        let now = unix_now();
        let (server, _commands) = Server::start(bind(&path, "x").unwrap(), state_line(7, now));
        assert_eq!(latest::<State>(&path), Ok(State { n: 7, read_at: now }));
        server.publish(state_line(8, now - 60.0));
        match latest::<State>(&path) {
            Err(Unavailable::Stale(age)) => assert!(age >= 59.0, "{age}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_cli_waits_for_its_reply_past_other_messages() {
        let dir = TempDir::new("socket");
        let path = dir.path("x.sock");
        let (server, commands) = Server::start(bind(&path, "x").unwrap(), state_line(1, 0.0));
        std::thread::spawn(move || {
            for c in commands {
                server.broadcast(r##"{"type":"color","current":"#000000"}"##);
                server.publish(state_line(2, 0.0));
                let reply = if c.line == "good" {
                    Reply::ok(State { n: 3, read_at: 0.0 })
                } else {
                    Reply::error(format!("unknown command '{}'", c.line))
                };
                server.reply(c.client, &reply_line(reply));
            }
        });
        let (raw, state) = request::<State>(&path, "x", "good").unwrap();
        assert_eq!(state.n, 3);
        assert!(
            raw.starts_with(r#"{"type":"reply","ok":true,"n":3"#),
            "{raw}"
        );
        assert_eq!(
            request::<State>(&path, "x", "bad"),
            Err("unknown command 'bad'".into())
        );
        let e = request::<State>(&dir.path("none.sock"), "x", "good").unwrap_err();
        assert!(e.contains("systemctl --user start x"), "{e}");
    }

    #[test]
    fn replies_are_flat_and_read_back() {
        let ok: Reply<State> = Reply::ok(State { n: 1, read_at: 2.0 });
        assert_eq!(
            serde_json::to_string(&ok).unwrap(),
            r#"{"ok":true,"n":1,"read_at":2.0}"#
        );
        let err: Reply<State> = Reply::error("nope");
        assert_eq!(
            serde_json::to_string(&err).unwrap(),
            r#"{"ok":false,"error":"nope"}"#
        );
        for r in [ok, err] {
            let m = Message::Reply(r);
            let back: Message = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
            assert_eq!(back, m);
        }
        let s = Message::State(State { n: 1, read_at: 2.0 });
        assert_eq!(
            serde_json::to_string(&s).unwrap(),
            r#"{"type":"state","n":1,"read_at":2.0}"#
        );
    }

    #[test]
    fn staleness_counts_from_read_at() {
        let s = State {
            n: 0,
            read_at: 100.0,
        };
        assert!(!s.is_stale(100.0 + STALE_AFTER));
        assert!(s.is_stale(100.0 + STALE_AFTER + 0.1));
        assert!(!s.is_stale(40.0), "clock set back");
        assert_eq!(s.age(103.5), 3.5);
    }
}
