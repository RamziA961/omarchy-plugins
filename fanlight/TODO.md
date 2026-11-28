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

Done.

`src/main.rs` parses arguments by hand. Use clap's derive API, as airflow
does, with the CLI in its own module (`src/cli.rs`) and `main.rs` only
calling it. Keep every command and its output as they are, `--json`
included, and keep the commands' tests passing.

## Ship a config template, with tests

airflow ships `airflow.toml` with every setting at its default and a line
on each, `bin/install` copies it into place only when there's none, and
tests keep it in step with the code. Do the same here.

- [ ] Decide what goes in it first. Today fanlight's only TOML is
      `~/.local/state/fanlight/settings.toml`, which the daemon rewrites
      on every change in the panel, so hand edits there get overwritten.
      A template fits the settings that are set by hand rather than from
      the panel (such as `vivid`, the LED count for unsized headers, or
      the OpenRGB address), in a config file of its own under
      `~/.config/`. The panel's choices stay in the state file.
- [ ] The template in the repo, `bin/install` copying it only when
      missing, `bin/uninstall` leaving it in place.
- [ ] Tests that the template parses, that its values equal the defaults,
      and that it names every setting and no unknown ones.
- [ ] A misspelled setting is an error with a warning that names it
      (`deny_unknown_fields`), as airflow's config is.

## Fix the Rust instructions

- [x] The README says `mise use -g rust`; Omarchy's own way is
      `omarchy install dev-env rust` (it installs clang and rustup).
- [x] `bin/install`'s "cargo not found" message says the same.
- [x] `bin/install` enables the widget right after asking the shell to
      rescan its plugins, but the rescan runs in the background, so on a
      fresh install `omarchy plugin enable` can say the plugin "is not
      known". Wait for it in `omarchy-shell shell listPlugins` first, as
      airflow's `bin/install` does.
- [x] `bin/install` fails from a shell that didn't read your profile,
      such as Claude Code's `!` commands: cargo lives in `~/.cargo/bin`,
      which only the profile puts on PATH. Look there, then ask mise,
      before giving up, as airflow's `bin/install` does.

## Clean-up pass

Once the items above are done, read the whole of fanlight again for:

- [x] Code nothing uses, and comments that no longer match the code
- [x] Parsing done by hand where serde and the `toml` crate would do,
      such as `theme.rs` reading the theme's `colors.toml` line by line
- [x] Logic written twice that could live in one place
- [x] README claims that are no longer true, such as saving a file in
      the installed plugin folder reloading the panel at once: airflow's
      panel kept its old code until the shell was restarted
- [x] `cargo clippy --all-targets` clean, and every test passing
