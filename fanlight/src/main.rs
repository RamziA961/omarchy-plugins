use fanlight::daemon;
use fanlight::engine::Command;
use fanlight::engine::Mode;
use fanlight::protocol::{Message, Reply, State};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::time::Duration;

const USAGE: &str = "\
fanlight - fade your fan lights through the Omarchy theme's colors

Usage:
  fanlight status             Show what the fans are doing
  fanlight cycle              Fade through the theme's colors
  fanlight color <name>       Hold one color: red, orange, yellow, green, cyan, blue, magenta
  fanlight interval <secs>    Seconds each color takes to fade into the next (1-60)
  fanlight vivid <0-1>        How far to saturate the theme's colors on the fans (default 1)
  fanlight on | off | toggle  Turn the lights on or off, keeping the mode
  fanlight daemon             Run the service the commands above talk to

Add --json to any command but daemon for the full state as JSON.
";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let as_json = take_flag(&mut args, "--json");
    match args.first().map(String::as_str) {
        None | Some("help" | "--help" | "-h") => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some("daemon") => match daemon::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(&format!("fanlight daemon: {e}")),
        },
        Some(_) => {
            let line = args.join(" ");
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
                    if as_json {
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
    }
}

fn take_flag(args: &mut Vec<String>, flag: &str) -> bool {
    let before = args.len();
    args.retain(|a| a != flag);
    args.len() != before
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
