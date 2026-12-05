# common

What airflow, halo and pulse share, so each plugin keeps only what's its
own. Each plugin is still its own binary, service and install; this is a
library they build against, from the workspace at the repo's root.

| Module | What's in it |
|---|---|
| `paths` | The XDG folders: config, state, and the runtime folder sockets live in |
| `sleep` | Noticing the machine slept, by comparing `/proc/uptime` with the monotonic clock, for daemons that act on waking |
| `sysfs` | Reading and writing sysfs files, and finding hwmon chips |
| `theme` | The Omarchy theme's `colors.toml`, and the yellow and red airflow and pulse warm through |
| `socket` | The socket each daemon serves its panel and CLI on, behaving the same in every plugin: the latest state on connect, a state every second and on any change, stamped `read_at`; a reply to a command, to its sender only; and the CLI's side, reading the state or sending a command |
| `toml_file` | Reading a config or state file (a missing or broken one gives the defaults, with a warning), saving one atomically, whole numbers for number settings, and `Watched`, a config a daemon reads again when it changes |
| `testing` | For the plugins' tests only, behind the `testing` feature: throwaway folders and the check that a config template matches the defaults |

## Shared QML

A plugin's panel can't import from a sibling folder, so each
`bin/install` copies `qml/` into the installed plugin, beside the
plugin's own files, and the panel uses them as its own types. A plugin
file with the same name as one here stops the install.

The shell's live reload doesn't always pick up changed QML; restart it
(`omarchy restart shell`) after changing anything here.

| File | What it is |
|---|---|
| `DaemonLink.qml` | The connection to the daemon's socket: reconnecting, the heartbeat and stale checks, sending commands, and the status and problem lines while the service is down or stuck, in strings of its own in `link-i18n/` |
| `BarClearPanel.qml` | A `KeyboardPanel` that leaves the bar out of its overlay, so a click on another widget opens it |
| `PanelBody.qml` | The panel's insides: the key catcher, scrolling, and the problem line at the bottom |
| `HeroHeader.qml` | The glyph, title and status at the top, with room at the end for a control |
| `ReadingRow.qml` | One reading: its name, and its value in figures that line up |

## Shared install steps

Each plugin's `bin/install` and `bin/uninstall` set `name`, source
`install.sh`, and call its steps in order: `build`, `install_config`,
`install_binary`, `install_units`, `start_service`, and
`remove_user_parts` to undo them. The panel's steps, `install_panel` and
`place_widget`, and `remove_panel` to undo them, run from the plugin's
`bin/install-panel` and `bin/uninstall-panel`, which `bin/install` and
`bin/uninstall` call, so a panel can be installed on its own. Anything
only one plugin needs, such as airflow's fan chip driver or halo's
OpenRGB server, stays in that plugin's script. The plugins don't know
about each other: each widget goes right after the tray the first time.

## Test

```bash
cargo test -p common       # from anywhere in the repo
cargo test --workspace     # every plugin
```
