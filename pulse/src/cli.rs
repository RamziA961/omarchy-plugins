//! The `pulse` command: what each subcommand does and how it prints.
//! `main.rs` only hands over to `run`.

use crate::config;
use crate::daemon;
use crate::procs::Program;
use crate::protocol::{self, Message, State};
use crate::sampler::{Sampler, Sources};
use clap::{Parser, Subcommand};
use common::theme::Heat;
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::time::Duration;

/// Watch how hard your machine is working.
#[derive(Parser)]
#[command(name = "pulse", version)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// One line: CPU, memory and GPU load
    Status {
        /// Print the full state as JSON, for scripts
        #[arg(long)]
        json: bool,
    },
    /// The busiest programs, by CPU and by memory
    Top {
        /// Print the full state as JSON, for scripts
        #[arg(long)]
        json: bool,
    },
    /// Run the service the commands above and the bar panel talk to
    Daemon,
}

/// Parses the arguments and runs the command, as `pulse` does.
pub fn run() -> ExitCode {
    let cli = Cli::parse();
    let (json, top) = match cli.command.unwrap_or(Command::Status { json: false }) {
        Command::Daemon => {
            return match daemon::run() {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("pulse daemon: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        Command::Status { json } => (json, false),
        Command::Top { json } => (json, true),
    };
    let state = current_state();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&state).expect("state serializes")
        );
    } else if top {
        print!("{}", top_table(&state));
    } else {
        println!("{}", summary(&state));
    }
    ExitCode::SUCCESS
}

/// Asks the daemon, which sends its state as soon as anyone connects.
/// When it isn't running, or is stuck sending old readings, takes two
/// readings here half a second apart instead, so `pulse status` always
/// answers.
fn current_state() -> State {
    from_daemon().unwrap_or_else(|| {
        let mut sampler = Sampler::new(Sources::system());
        std::thread::sleep(Duration::from_millis(500));
        sampler.read(
            &config::load(&config::path()),
            Heat::load(&common::theme::path()),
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
            "pulse: the service's readings are {:.0}s old; reading directly",
            state.age(now)
        );
        return None;
    }
    Some(state)
}

/// `CPU 12% · Memory 32%, 9.7 of 30.0 GiB · GPU 6%`
fn summary(state: &State) -> String {
    let mut parts = Vec::new();
    if let Some(p) = state.cpu.percent {
        parts.push(format!("CPU {p:.0}%"));
    }
    if let Some(m) = &state.memory {
        parts.push(format!(
            "Memory {:.0}%, {} of {}",
            m.percent,
            size(m.usage.used),
            size(m.usage.total)
        ));
    }
    // The main card only; `--json` has every one.
    if let Some(busy) = state.gpus.first().and_then(|g| g.reading.busy) {
        parts.push(format!("GPU {busy:.0}%"));
    }
    parts.join(" · ")
}

/// ```text
/// By CPU
///   cargo (3)       24%
/// By memory
///   brave (31)    3.1 GiB
/// ```
fn top_table(state: &State) -> String {
    let label = |p: &Program| {
        if p.count > 1 {
            format!("{} ({})", p.name, p.count)
        } else {
            p.name.clone()
        }
    };
    let width = state
        .top_cpu
        .iter()
        .chain(&state.top_memory)
        .map(|p| label(p).chars().count())
        .max()
        .unwrap_or(0);
    let mut out = String::from("By CPU\n");
    if state.top_cpu.is_empty() {
        out += "  Nothing busy\n";
    }
    for p in &state.top_cpu {
        out += &format!("  {:width$}  {:>8}\n", label(p), format!("{:.1}%", p.cpu));
    }
    out += "By memory\n";
    for p in &state.top_memory {
        out += &format!("  {:width$}  {:>8}\n", label(p), size(p.memory));
    }
    out
}

/// Bytes the way people read them: `9.7 GiB`, `512 MiB`.
pub fn size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    let b = bytes as f64;
    if b >= KIB * KIB * KIB {
        format!("{:.1} GiB", b / (KIB * KIB * KIB))
    } else if b >= KIB * KIB {
        format!("{:.0} MiB", b / (KIB * KIB))
    } else {
        format!("{:.0} KiB", b / KIB)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Usage;
    use crate::protocol::{Cpu, Gpu, Memory};

    const GIB: u64 = 1024 * 1024 * 1024;

    fn state() -> State {
        State {
            cpu: Cpu {
                percent: Some(12.4),
                ..Default::default()
            },
            memory: Some(Memory {
                usage: Usage {
                    total: 30 * GIB,
                    used: 9 * GIB + GIB / 2,
                    ..Default::default()
                },
                percent: 31.7,
                history: vec![],
            }),
            gpus: vec![Gpu {
                name: "Radeon RX 9070".into(),
                reading: crate::gpu::Reading {
                    busy: Some(6.0),
                    ..Default::default()
                },
                history: vec![],
            }],
            top_cpu: vec![Program {
                name: "cargo".into(),
                count: 3,
                cpu: 24.0,
                memory: GIB,
            }],
            top_memory: vec![Program {
                name: "brave".into(),
                count: 31,
                cpu: 1.0,
                memory: 3 * GIB,
            }],
            busy: 70.0,
            maxed: 90.0,
            theme: common::theme::Heat::default(),
            read_at: 0.0,
        }
    }

    #[test]
    fn summary_names_cpu_memory_and_the_main_gpu() {
        assert_eq!(
            summary(&state()),
            "CPU 12% · Memory 32%, 9.5 GiB of 30.0 GiB · GPU 6%"
        );
    }

    #[test]
    fn summary_leaves_out_what_isnt_there() {
        let mut s = state();
        s.memory = None;
        s.gpus.clear();
        assert_eq!(summary(&s), "CPU 12%");
    }

    #[test]
    fn top_lists_programs_with_their_process_count() {
        assert_eq!(
            top_table(&state()),
            "By CPU\n  cargo (3)      24.0%\nBy memory\n  brave (31)   3.0 GiB\n"
        );
        let mut s = state();
        s.top_cpu.clear();
        assert!(top_table(&s).contains("Nothing busy"));
    }

    #[test]
    fn sizes_read_naturally() {
        assert_eq!(size(512 * 1024 * 1024), "512 MiB");
        assert_eq!(size(3 * GIB / 2), "1.5 GiB");
        assert_eq!(size(2048), "2 KiB");
    }
}
