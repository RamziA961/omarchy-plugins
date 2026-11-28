# fanlight to-do

## Rename fanlight

The name isn't a keeper. Pick a new one, then rename everything that
carries it, and move what's already installed across so nothing is lost:

- [ ] The crate and binary (`Cargo.toml`, `~/.local/bin/fanlight`)
- [ ] Both user services (`fanlight.service`, `fanlight-openrgb.service`)
- [ ] The socket (`$XDG_RUNTIME_DIR/fanlight.sock`) and the client name
      sent to OpenRGB
- [ ] The settings folder (`~/.local/state/fanlight/`): carry the
      existing `settings.toml` over
- [ ] The plugin ID (`fanlight.panel`), its folder in
      `~/.config/omarchy/plugins/`, and the bar placement in
      `~/.config/omarchy/shell.json`, so the widget stays where it is
- [ ] Strings, the README, and airflow's `bin/install`, which places its
      widget after `fanlight.panel`
- [ ] `bin/install` takes the old install down (services, binary, plugin)
      before putting the new one up

## Move the CLI to clap

`src/main.rs` parses arguments by hand. Use clap's derive API, as airflow
does, with the CLI in its own module (`src/cli.rs`) and `main.rs` only
calling it. Keep every command and its output as they are, `--json`
included, and keep the commands' tests passing.

## Fix the Rust instructions

- [ ] The README says `mise use -g rust`; Omarchy's own way is
      `omarchy install dev-env rust` (it installs clang and rustup).
- [ ] `bin/install`'s "cargo not found" message says the same.
- [ ] `bin/install` fails from a shell that didn't read your profile,
      such as Claude Code's `!` commands: cargo lives in `~/.cargo/bin`,
      which only the profile puts on PATH. Look there, then ask mise,
      before giving up, as airflow's `bin/install` does.
