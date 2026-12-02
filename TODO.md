# To-do

Open work for every plugin in this repo, in one place. Finished items are
deleted, not ticked: the git history has them.

## Sharing code between the plugins

The workspace and `common` (paths, sysfs, the theme, the TOML files, test
helpers) are in place. What's left:

- **One socket behaviour for every daemon**, in `common::socket`: a
  client gets the latest state as soon as it connects; state goes out
  every second and on any change, stamped with `read_at`; a command gets
  a reply to its sender only, `{ok, error}` with the new state on
  success; a client that leaves is dropped at once; a plugin can send
  message types of its own, such as halo's `color`. Plus the client side
  the CLIs share: read the state, send a command and wait for the reply.
  - halo gains the heartbeat and `read_at`, and its panel says when the
    readings have stopped, as airflow's and pulse's do.
  - airflow answers `profile <name>` with the state after the fans were
    set, so its CLI stops waiting for the next state.
  - Each daemon's end-to-end test must pass unchanged on what the panels
    receive.
- **Shared QML.** A `common/qml/` that each `bin/install` copies beside
  the plugin's own files, since a plugin can't import from a sibling:
  the panel frame (the bar mask, key catcher and scrolling), `Reading`,
  `Hero`, and the socket's connect, reconnect and stale checks.
- **Shared install steps.** A `common/install.sh` each `bin/install`
  sources: finding Rust, building and testing, copying the plugin,
  enabling the service, placing the widget. airflow keeps its MSI driver
  steps.
- **airflow's and halo's `probe` examples collide** in the workspace's
  `target/`; Cargo warns, and may refuse in a future version. The
  likely fix: make each a CLI command, `airflow probe` and `halo probe`,
  so it works wherever the plugin is installed. `fantest` and
  `lighttest` stay examples.

## airflow

Parked: considered, and not worth building until there's a need.

### Custom curves

The four curves (Quiet, Balanced, Performance, Full) are fixed in
`airflow/src/control.rs`. Let people tune them, or add their own, in the
config.

- Decide the shape first. Probably a `[profiles.<name>]` table per
  profile with a list of points, such as
  `points = [[40, 30], [55, 40], [65, 55], [75, 75], [85, 100]]`
  (°C, percent). A table named like a built-in one replaces it; a new
  name adds a profile. BIOS and Full can't be redefined.
- Check every curve when the config loads: at least one point,
  temperatures rising, speeds within 0–100% and never falling as the
  temperature rises. A bad curve is reported in the log and left out,
  as a misspelled setting is, without turning control off for the
  others.
- Keep the rules every profile follows whatever the curve says: the
  `min` floor, full speed at 90°C or with no CPU reading, the slow fall
  and the dead band.
- The profile list stops being fixed: the daemon sends the names it
  has, the panel builds its buttons from them (watch the width with
  more than five), `airflow profile` accepts them, and the saved
  profile falls back to BIOS if it no longer exists.
- The config template and the README's profile table cover it, and
  tests keep the template in step with the defaults, as now.

### Switch profiles automatically

Pick a profile by what the machine is doing, such as Performance while a
game or a build runs and Quiet otherwise. The curves already follow load
through temperature, so this only adds acting before the heat arrives.
Needs custom curves first, since rules pick profiles by name.

- Decide what triggers a switch. Candidates: a named program running
  (`steam`, `cargo`), sustained CPU or GPU load, the time of day, or
  Omarchy's power profile. Start with one; programs running is the
  easiest to understand.
- Rules in the config, such as
  `[[auto]] when = "running"  program = "cargo"  profile = "performance"`,
  checked in order, with a fallback profile when none match.
- A profile picked by hand wins until it's changed back to
  "automatic", or for a set time, so the automation never fights you.
  The panel shows which is in charge.
- Don't flap: a trigger has to hold for a few seconds before
  switching, and the switch back waits longer, as the fans' slow fall
  does.
- Every automatic switch is logged with its reason, and shows in the
  panel and the tooltip.

## halo

Nothing open.

## pulse

Nothing open.
