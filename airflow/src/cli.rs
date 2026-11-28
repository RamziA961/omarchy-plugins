//! The `airflow` command: what each subcommand does and how it prints.
//! `main.rs` only hands over to `run`.

use crate::config::{self, Mode};
use crate::control::Profile;
use crate::controller::ControlState;
use crate::daemon::{self, Sources};
use crate::fanchip::{self, FanChip};
use crate::groups::Group;
use crate::hwmon;
use crate::protocol::{self, Message, State};
use clap::{Parser, Subcommand};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

/// Watch your machine's temperatures and fan speeds.
#[derive(Parser)]
#[command(name = "airflow", version)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// One line: the CPU and GPU temperatures and the fans' speeds
    Status {
        /// Print the full state as JSON, for scripts
        #[arg(long)]
        json: bool,
    },
    /// Every temperature and fan, grouped by chip
    Sensors {
        /// Print the full state as JSON, for scripts
        #[arg(long)]
        json: bool,
    },
    /// Show the fan profile, or pick one: bios, quiet, balanced, performance, full
    Profile {
        #[arg(value_enum)]
        name: Option<Profile>,
    },
    /// Hand every fan airflow drives back to the BIOS (the service does this when it stops)
    Release,
    /// Run the service the commands above and the bar panel talk to
    Daemon,
}

const NOT_RUNNING: &str =
    "the airflow service isn't running. Start it with: systemctl --user start airflow";

/// Parses the arguments and runs the command, as `airflow` does.
pub fn run() -> ExitCode {
    let cli = Cli::parse();
    let (json, full) = match cli.command.unwrap_or(Command::Status { json: false }) {
        Command::Daemon => {
            return match daemon::run() {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("airflow daemon: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        Command::Profile { name } => return profile(name),
        Command::Release => return release(),
        Command::Status { json } => (json, false),
        Command::Sensors { json } => (json, true),
    };
    let state = current_state();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&state).expect("state serializes")
        );
    } else if full {
        print!("{}", table(&state.groups));
        if let Some(control) = &state.control {
            print!("{}", control_table(control));
        }
    } else {
        println!("{}", summary(&state));
    }
    if state.groups.is_empty() {
        eprintln!("airflow: no sensors found under {}", hwmon::ROOT);
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Asks the daemon, which sends its state as soon as anyone connects.
/// When it isn't running, or is stuck sending old readings, reads the
/// sensors here instead: reading needs nothing the daemon has, so
/// `airflow status` always works.
fn current_state() -> State {
    from_daemon().unwrap_or_else(|| {
        let sources = Sources::system();
        sources.read_state(&config::load(&sources.config))
    })
}

fn from_daemon() -> Option<State> {
    let stream = UnixStream::connect(daemon::socket_path()).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    // The first line a client gets is always the state.
    let Message::State(state) = serde_json::from_str(&line).ok()? else {
        return None;
    };
    let now = protocol::unix_now();
    if state.is_stale(now) {
        eprintln!(
            "airflow: the service's readings are {:.0}s old; reading the sensors directly",
            state.age(now)
        );
        return None;
    }
    Some(state)
}

/// `airflow profile`: shows the profile and mode, or sends a new profile
/// to the service, which saves it and drives the fans by it at once.
fn profile(name: Option<Profile>) -> ExitCode {
    let Some(profile) = name else {
        return match from_daemon().and_then(|s| s.control) {
            Some(c) => {
                println!("{}", profile_line(&c));
                ExitCode::SUCCESS
            }
            None => fail(NOT_RUNNING),
        };
    };
    match request(&format!("profile {}", profile.name())) {
        // The state that follows the reply has the new profile, and says
        // whether control is off or a dry run, so nobody waits for fans
        // that won't change.
        Ok(Some(State {
            control: Some(c), ..
        })) => {
            println!("{}", profile_line(&c));
            ExitCode::SUCCESS
        }
        Ok(_) => {
            println!("Profile: {}", profile.name());
            ExitCode::SUCCESS
        }
        Err(e) => fail(&e),
    }
}

/// `Profile: balanced (dry run)`
fn profile_line(c: &ControlState) -> String {
    let mode = match c.mode {
        Mode::Off => " (control is off in the config)",
        Mode::DryRun => " (dry run: nothing is set)",
        Mode::On => "",
    };
    format!("Profile: {}{mode}", c.profile.name())
}

/// Sends one command and waits for the service's answer to it, skipping
/// the states every client also receives. On success, returns the first
/// state after the answer, which the command's effect is in: the service
/// sends one after every reading, and takes one at once after a change.
fn request(line: &str) -> Result<Option<State>, String> {
    let mut stream =
        UnixStream::connect(daemon::socket_path()).map_err(|_| NOT_RUNNING.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .map_err(|e| e.to_string())?;
    writeln!(stream, "{line}").map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    let mut next = || -> Result<Message, String> {
        let mut text = String::new();
        match reader.read_line(&mut text) {
            Ok(0) => Err("the airflow service closed the connection".into()),
            Ok(_) => serde_json::from_str(text.trim())
                .map_err(|e| format!("bad message from the service: {e}")),
            Err(_) => Err("the airflow service didn't answer".into()),
        }
    };
    loop {
        if let Message::Reply { ok, error } = next()? {
            if !ok {
                return Err(error.unwrap_or_else(|| "the service refused that".into()));
            }
            break;
        }
    }
    loop {
        match next() {
            Ok(Message::State(state)) => return Ok(Some(state)),
            Ok(_) => continue,
            // The command was done; only the follow-up didn't come.
            Err(_) => return Ok(None),
        }
    }
}

/// `airflow release`: hands back every fan anything drives on the fan chip
/// and stops the safety timer. The service runs it when it stops, crashed
/// or not. With nothing to hand back it writes nothing.
fn release() -> ExitCode {
    let Some(dir) = fanchip::find(Path::new(hwmon::ROOT)) else {
        return ExitCode::SUCCESS;
    };
    match FanChip::at(dir).release_all() {
        Ok(0) => ExitCode::SUCCESS,
        Ok(n) => {
            println!("airflow: handed {n} fan(s) back to the BIOS");
            ExitCode::SUCCESS
        }
        Err(e) => fail(&format!("couldn't hand the fans back to the BIOS: {e}")),
    }
}

fn fail(message: &str) -> ExitCode {
    eprintln!("airflow: {message}");
    ExitCode::FAILURE
}

/// `Cool · CPU 42°C · GPU 26°C · 3 fans, 651–854 RPM`
fn summary(state: &State) -> String {
    let mut parts = Vec::new();
    if let Some(feel) = state.feel {
        parts.push(feel.word().to_string());
    }
    for (name, t) in [("CPU", state.cpu), ("GPU", state.gpu)] {
        if let Some(t) = t {
            parts.push(format!("{name} {t:.0}°C"));
        }
    }
    // Spinning fans only: an idle graphics card fan isn't one to count.
    let rpms: Vec<u32> = state
        .groups
        .iter()
        .flat_map(|g| g.fans.iter().map(|f| f.rpm))
        .filter(|rpm| *rpm > 0)
        .collect();
    match (rpms.iter().min(), rpms.iter().max()) {
        (Some(lo), Some(hi)) if lo == hi => parts.push(format!("{} fans, {lo} RPM", rpms.len())),
        (Some(lo), Some(hi)) => parts.push(format!("{} fans, {lo}–{hi} RPM", rpms.len())),
        _ => {}
    }
    parts.join(" · ")
}

fn table(groups: &[Group]) -> String {
    let width = groups
        .iter()
        .flat_map(|g| {
            g.temps
                .iter()
                .map(|t| &t.label)
                .chain(g.fans.iter().map(|f| &f.label))
        })
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    for group in groups {
        out += &format!("{}\n", group.part.title());
        for t in &group.temps {
            out += &format!("  {:width$}  {:>6.1}°C\n", t.label, t.celsius);
        }
        for f in &group.fans {
            if f.rpm == 0 {
                out += &format!("  {:width$}  {:>9}\n", f.label, "Idle");
            } else {
                out += &format!("  {:width$}  {:>5} RPM\n", f.label, f.rpm);
            }
        }
    }
    out
}

/// Under `airflow sensors`, when control isn't off:
/// ```text
/// Fan control: balanced (dry run: nothing is set)
///   System fan 2     55%  curve
/// ```
fn control_table(c: &ControlState) -> String {
    if c.mode == Mode::Off {
        return String::new();
    }
    let mut out = format!(
        "Fan control: {}\n",
        profile_line(c).trim_start_matches("Profile: ")
    );
    if !c.problem.is_empty() {
        out += &format!("  Not driving the fans: {}\n", c.problem);
    }
    let width = c
        .fans
        .iter()
        .map(|f| f.label.chars().count())
        .max()
        .unwrap_or(0);
    for f in &c.fans {
        match (f.percent, f.why) {
            (Some(p), Some(why)) => {
                out += &format!("  {:width$}  {:>4.0}%  {}\n", f.label, p, why.word());
            }
            _ => out += &format!("  {:width$}  BIOS\n", f.label),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::hwmon::{Chip, Fan, Kind, Temp};
    use crate::theme::Theme;

    fn chip(kind: Kind, temps: &[(&str, f64)], fans: &[u32]) -> Chip {
        Chip {
            kind,
            driver: "test".into(),
            temps: temps
                .iter()
                .map(|(l, c)| Temp {
                    label: (*l).into(),
                    celsius: *c,
                })
                .collect(),
            fans: fans
                .iter()
                .enumerate()
                .map(|(i, rpm)| Fan {
                    label: format!("Fan {i}"),
                    rpm: *rpm,
                })
                .collect(),
        }
    }

    fn state(chips: &[Chip]) -> State {
        State::new(chips, &Config::default(), Theme::default())
    }

    #[test]
    fn summary_names_the_feel_cpu_gpu_and_spinning_fans() {
        let s = state(&[
            chip(Kind::Cpu, &[("Tctl", 42.4)], &[]),
            chip(Kind::Gpu, &[("Edge", 26.0), ("Hotspot", 28.0)], &[0]),
            chip(Kind::Board, &[("CPU", 42.0)], &[651, 804, 854]),
        ]);
        assert_eq!(
            summary(&s),
            "Cool · CPU 42°C · GPU 26°C · 3 fans, 651–854 RPM"
        );
    }

    #[test]
    fn summary_leaves_out_what_isnt_there() {
        assert_eq!(
            summary(&state(&[chip(Kind::Cpu, &[("Tctl", 70.0)], &[])])),
            "Toasty · CPU 70°C"
        );
        assert_eq!(summary(&state(&[])), "");
    }

    #[test]
    fn an_idle_fan_reads_idle() {
        let s = state(&[chip(Kind::Gpu, &[("Edge", 26.0)], &[0])]);
        assert!(
            table(&s.groups).contains("GPU fan       Idle"),
            "{}",
            table(&s.groups)
        );
    }
}
