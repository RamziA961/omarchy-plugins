//! The `airflow` command: what each subcommand does and how it prints.
//! `main.rs` only hands over to `run`.

use crate::config;
use crate::daemon;
use crate::hwmon::{self, Chip, Kind};
use crate::protocol::{self, Message, State};
use clap::{Parser, Subcommand};
use std::io::{BufRead, BufReader};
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
    /// Run the service the commands above and the bar panel talk to
    Daemon,
}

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
        print!("{}", table(&state.chips));
    } else {
        println!("{}", summary(&state.chips));
    }
    if state.chips.is_empty() {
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
        State::new(
            hwmon::read_all(Path::new(hwmon::ROOT)),
            &config::load(&config::path()),
        )
    })
}

fn from_daemon() -> Option<State> {
    let stream = UnixStream::connect(daemon::socket_path()).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    let Message::State(state) = serde_json::from_str(&line).ok()?;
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

/// `CPU 32°C · GPU 41°C · 3 fans, 585–630 RPM`
fn summary(chips: &[Chip]) -> String {
    let mut parts = Vec::new();
    for kind in [Kind::Cpu, Kind::Gpu] {
        if let Some(t) = chips
            .iter()
            .filter(|c| c.kind == kind)
            .find_map(Chip::main_temp)
        {
            parts.push(format!("{} {:.0}°C", kind.title(), t));
        }
    }
    let rpms: Vec<u32> = chips
        .iter()
        .filter(|c| c.kind == Kind::Board)
        .flat_map(|c| c.fans.iter().map(|f| f.rpm))
        .collect();
    match (rpms.iter().min(), rpms.iter().max()) {
        (Some(lo), Some(hi)) if lo == hi => parts.push(format!("{} fans, {lo} RPM", rpms.len())),
        (Some(lo), Some(hi)) => parts.push(format!("{} fans, {lo}–{hi} RPM", rpms.len())),
        _ => {}
    }
    parts.join(" · ")
}

fn table(chips: &[Chip]) -> String {
    let width = chips
        .iter()
        .flat_map(|c| {
            c.temps
                .iter()
                .map(|t| &t.label)
                .chain(c.fans.iter().map(|f| &f.label))
        })
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    for chip in chips {
        out += &format!("{} ({})\n", chip.kind.title(), chip.driver);
        for t in &chip.temps {
            out += &format!("  {:width$}  {:>6.1}°C\n", t.label, t.celsius);
        }
        for f in &chip.fans {
            out += &format!("  {:width$}  {:>5} RPM\n", f.label, f.rpm);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hwmon::{Fan, Temp};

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
                    channel: i as u32 + 1,
                })
                .collect(),
        }
    }

    #[test]
    fn summary_names_cpu_gpu_and_the_fan_range() {
        let chips = [
            chip(Kind::Cpu, &[("Tctl", 32.4)], &[]),
            chip(Kind::Gpu, &[("Edge", 41.0), ("Hotspot", 45.0)], &[0]),
            chip(Kind::Board, &[("CPU", 32.0)], &[617, 585, 630]),
        ];
        assert_eq!(summary(&chips), "CPU 32°C · GPU 41°C · 3 fans, 585–630 RPM");
    }

    #[test]
    fn summary_leaves_out_what_isnt_there() {
        assert_eq!(
            summary(&[chip(Kind::Cpu, &[("Tctl", 50.0)], &[])]),
            "CPU 50°C"
        );
    }
}
