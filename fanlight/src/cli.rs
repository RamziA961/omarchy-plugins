//! The `fanlight` command: what each subcommand does and how it prints.
//! `main.rs` only hands over to `run`.
//!
//! Every command but `daemon` is sent to the service as one line, such as
//! `color blue`, and checked by `engine::Command::parse` first, the same
//! parser the service uses, so the ranges live in one place.

use crate::daemon;
use crate::engine::{Command, Mode};
use crate::protocol::{Message, Reply, State};
use crate::theme;
use clap::{CommandFactory, Parser, Subcommand};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::time::Duration;

/// Fade your fan lights through the Omarchy theme's colors.
#[derive(Parser)]
#[command(name = "fanlight", version)]
struct Cli {
    /// Print the full state as JSON, for scripts
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show what the fans are doing
    Status,
    /// Fade through the theme's colors
    Cycle,
    /// Hold one color
    Color {
        #[arg(value_parser = theme::NAMES)]
        name: String,
    },
    /// Seconds each color takes to fade into the next (1-60)
    Interval { secs: f64 },
    /// How far to saturate the theme's colors on the fans, 0 to 1 (default 1)
    Vivid { amount: f64 },
    /// Turn the lights on, keeping the mode
    On,
    /// Turn the lights off, keeping the mode
    Off,
    /// Turn the lights on or off
    Toggle,
    /// Run the service the commands above talk to
    Daemon,
}

impl Cmd {
    /// The line the service takes, such as `color blue`.
    fn line(&self) -> String {
        match self {
            Cmd::Status => "status".into(),
            Cmd::Cycle => "cycle".into(),
            Cmd::Color { name } => format!("color {name}"),
            Cmd::Interval { secs } => format!("interval {secs}"),
            Cmd::Vivid { amount } => format!("vivid {amount}"),
            Cmd::On => "on".into(),
            Cmd::Off => "off".into(),
            Cmd::Toggle => "toggle".into(),
            Cmd::Daemon => "daemon".into(),
        }
    }
}

/// Parses the arguments and runs the command, as `fanlight` does.
pub fn run() -> ExitCode {
    let cli = Cli::parse();
    let Some(cmd) = cli.command else {
        // No command: the help, as before clap.
        let _ = Cli::command().print_help();
        return ExitCode::SUCCESS;
    };
    if let Cmd::Daemon = cmd {
        return match daemon::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(&format!("fanlight daemon: {e}")),
        };
    }
    let line = cmd.line();
    if line != "status"
        && let Err(e) = Command::parse(&line)
    {
        return fail(&format!("fanlight: {e}"));
    }
    match request(&line) {
        Ok((
            raw,
            Reply {
                ok: true,
                state: Some(state),
                ..
            },
        )) => {
            if cli.json {
                println!("{raw}");
            } else {
                print!("{}", summary(&state));
            }
            ExitCode::SUCCESS
        }
        Ok((_, reply)) => fail(&format!(
            "fanlight: {}",
            reply.error.as_deref().unwrap_or("the service refused that")
        )),
        Err(e) => fail(&format!("fanlight: {e}")),
    }
}

fn fail(message: &str) -> ExitCode {
    eprintln!("{message}");
    ExitCode::FAILURE
}

/// Sends one command and returns the daemon's reply to it, skipping the
/// state and color lines every client also receives.
fn request(line: &str) -> Result<(String, Reply), String> {
    let path = daemon::socket_path();
    let mut stream = UnixStream::connect(&path).map_err(|_| {
        "the fanlight service isn't running. Start it with: systemctl --user start fanlight"
            .to_string()
    })?;
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .map_err(|e| e.to_string())?;
    writeln!(stream, "{line}").map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    loop {
        let mut text = String::new();
        match reader.read_line(&mut text) {
            Ok(0) => return Err("the fanlight service closed the connection".into()),
            Ok(_) => {}
            Err(_) => return Err("the fanlight service didn't answer".into()),
        }
        let message: Message = serde_json::from_str(text.trim())
            .map_err(|e| format!("bad reply from the service: {e}"))?;
        if let Message::Reply(reply) = message {
            return Ok((text.trim().to_string(), reply));
        }
    }
}

fn summary(state: &State) -> String {
    let mut out = if !state.power {
        "Off\n".to_string()
    } else if state.mode == Mode::Cycle {
        format!(
            "Cycling through the theme's colors, {}s each\n",
            state.interval
        )
    } else {
        let hex = state
            .palette
            .iter()
            .find(|p| p.name == state.color)
            .map_or("", |p| p.hex.as_str());
        format!("Holding {} {hex}\n", state.color)
    };
    if !state.devices.is_empty() {
        out += &format!("Fans: {}\n", state.devices.join(", "));
    }
    if !state.problem.is_empty() {
        out += &format!("Problem: {}\n", state.problem);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Swatch;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("fanlight").chain(args.iter().copied()))
    }

    #[test]
    fn commands_become_the_lines_the_service_takes() {
        let cases: [(&[&str], &str); 7] = [
            (&["status"], "status"),
            (&["cycle"], "cycle"),
            (&["color", "blue"], "color blue"),
            (&["interval", "8"], "interval 8"),
            (&["interval", "8.5"], "interval 8.5"),
            (&["vivid", "0.5"], "vivid 0.5"),
            (&["toggle"], "toggle"),
        ];
        for (args, line) in cases {
            assert_eq!(
                parse(args).unwrap().command.unwrap().line(),
                line,
                "{args:?}"
            );
        }
    }

    #[test]
    fn json_goes_anywhere_and_no_command_is_allowed() {
        assert!(parse(&["--json", "status"]).unwrap().json);
        assert!(parse(&["status", "--json"]).unwrap().json);
        assert!(parse(&[]).unwrap().command.is_none());
    }

    #[test]
    fn clap_names_the_colors_and_the_engine_checks_the_ranges() {
        let e = parse(&["color", "pink"]).err().unwrap().to_string();
        assert!(e.contains("magenta"), "{e}");
        assert!(parse(&["interval", "soon"]).is_err());
        // In range for clap, out of range for the engine, which says why.
        let line = parse(&["interval", "0"]).unwrap().command.unwrap().line();
        assert!(Command::parse(&line).unwrap_err().contains("between"));
    }

    #[test]
    fn summary_says_what_the_fans_do() {
        let mut s = State {
            power: true,
            mode: Mode::Fixed,
            color: "blue".into(),
            interval: 6.0,
            vivid: 1.0,
            palette: vec![Swatch {
                name: "blue".into(),
                hex: "#7aa2f7".into(),
            }],
            border: "#7aa2f7".into(),
            current: "#7aa2f7".into(),
            connected: true,
            devices: vec!["MSI MYSTIC LIGHT".into()],
            problem: String::new(),
        };
        assert_eq!(
            summary(&s),
            "Holding blue #7aa2f7\nFans: MSI MYSTIC LIGHT\n"
        );
        s.mode = Mode::Cycle;
        assert!(summary(&s).starts_with("Cycling through the theme's colors, 6s each\n"));
        s.power = false;
        s.problem = "Lost OpenRGB".into();
        assert_eq!(
            summary(&s),
            "Off\nFans: MSI MYSTIC LIGHT\nProblem: Lost OpenRGB\n"
        );
    }
}
