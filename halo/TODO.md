# halo to-do

## Rename fanlight to halo

Done: the crate, binary, services, socket, client name, settings and
config folders, plugin ID and strings carry the new name, and
`bin/install` moves an existing fanlight install across: it takes the old
services, binary and plugin down, moves the settings and config, and puts
the widget where fanlight's was.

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

- [x] Decide what goes in it first. Today halo's only TOML is
      `~/.local/state/halo/settings.toml`, which the daemon rewrites
      on every change in the panel, so hand edits there get overwritten.
      A template fits the settings that are set by hand rather than from
      the panel (such as `vivid`, the LED count for unsized headers, or
      the OpenRGB address), in a config file of its own under
      `~/.config/`. The panel's choices stay in the state file.
- [x] The template in the repo, `bin/install` copying it only when
      missing, `bin/uninstall` leaving it in place.
- [x] Tests that the template parses, that its values equal the defaults,
      and that it names every setting and no unknown ones.
- [x] A misspelled setting is an error with a warning that names it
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

Once the items above are done, read the whole of halo again for:

- [x] Code nothing uses, and comments that no longer match the code
- [x] Parsing done by hand where serde and the `toml` crate would do,
      such as `theme.rs` reading the theme's `colors.toml` line by line
- [x] Logic written twice that could live in one place
- [x] README claims that are no longer true, such as saving a file in
      the installed plugin folder reloading the panel at once: airflow's
      panel kept its old code until the shell was restarted
- [x] `cargo clippy --all-targets` clean, and every test passing
