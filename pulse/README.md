# pulse

How hard your machine is working, in the Omarchy bar.

- **A graph of the CPU's load in the bar**, over the last 20 seconds. It
  keeps the bar's own color until the CPU gets busy, then turns the theme's
  yellow at 70% and its red at 90%.
- **The last two minutes in its panel**: the whole CPU, each core, memory
  and swap, and each graphics card's load, video memory, power and clock.
- **The busiest programs**, by CPU and by memory, with a program's
  processes added together, so a browser shows as one line.
- **History from the moment you open it.** A small service keeps reading in
  the background, so the graphs are already full when the panel opens.
- **Never stale without saying so.** If the readings stop, the graph dims
  and the panel says why.

Graphics cards show when their driver reports how busy they are, as AMD's
`amdgpu` does. Integrated graphics shows once it has done something in the
last two minutes.

## Install

You need Rust, which Omarchy installs with:

```bash
omarchy install dev-env rust
```

Then, from this folder, as yourself:

```bash
bin/install
```

That builds pulse, runs its tests, and installs it for your user. Nothing
needs sudo: pulse only reads `/proc` and `/sys`.

| What | Where |
|---|---|
| The daemon and CLI | `~/.local/bin/pulse` |
| A user service, started at login | `~/.config/systemd/user/pulse.service` |
| The bar panel | `~/.config/omarchy/plugins/pulse/` |
| The config, only if you have none | `~/.config/pulse/pulse.toml` |

The first install puts the widget right after the tray. Move it with `omarchy bar move pulse.panel --after <widget>`, and
later installs leave it where you put it.

Run `bin/install` again after any change. If the panel changed, restart the
shell with `omarchy-restart-shell` to load it: a running panel keeps its old
code until then. After a change to the panel alone, `bin/install-panel` is
enough: it skips the build and the service (`mise run panels pulse` from the
repo's root also restarts the shell).

To remove it all, run `bin/uninstall`. Your config is kept. To only take
the widget off the bar, run `omarchy plugin disable pulse.panel`.

## Use

Click the graph to open the panel. Tab moves to the next bar panel, Up and
Down scroll when the panel is taller than the screen, and Esc closes it.

The CPU's figure is the share of every core's time spent busy, as `top`
shows on its first line. A program's CPU is its share of the same whole,
so the programs add up to the CPU's figure: one program keeping one core
of sixteen busy reads about 6%.

The **load average**, such as `1 min 2.70 · 5 min 1.47 · 15 min 1.18`, is
how many programs were running or waiting for a core, averaged over the
last 1, 5 and 15 minutes. It isn't a percentage: compare it with the number
of cores. On a 16-thread CPU, 16 means every core was kept busy, and more
means programs were queuing. Linux also counts programs waiting on a disk,
so a slow drive can raise it while the CPU is idle.

**Used** memory is everything but what Linux says is available, as `btop`
and GNOME's monitor count it. **Cache** is files kept in memory, handed
back as soon as anything needs the room. A program's memory adds up its
processes' resident memory, which counts memory they share more than once:
a fair guide to which program is biggest, not an exact figure.

### From the terminal

```bash
pulse status           # CPU 12% · Memory 36%, 10.9 GiB of 30.4 GiB · GPU 6%
pulse top              # the busiest programs, by CPU and by memory
pulse status --json    # everything, for scripts
```

They ask the service. When it isn't running, or has stopped sending fresh
readings, they take two readings themselves half a second apart, so they
always answer.

## Config

`~/.config/pulse/pulse.toml`:

```toml
# The load, in percent, where the graphs turn the theme's yellow, then
# red: the CPU's in the bar, and each graph's in the panel. Yellow has to
# be below red.
busy = 70
maxed = 90
```

pulse picks up changes within a second. A setting left out takes its
default. A file that isn't valid TOML, a misspelled setting, or values that
don't make sense together (yellow at or above red, outside 1–100%) give the
defaults, and the service's log says what was wrong.

## Troubleshooting

- **The graph is dim, or the panel says the service isn't running.** Start
  it with `systemctl --user start pulse`. Its log is
  `journalctl --user -u pulse`.
- **The panel says the readings stopped.** The service is running but hasn't
  sent anything for a few seconds. Its log should say why; restarting it with
  `systemctl --user restart pulse` usually helps.
- **There's no GPU section.** The card's driver doesn't report how busy it
  is. NVIDIA's own driver and most Intel graphics don't.
- **A config change does nothing.** Look for a warning in
  `journalctl --user -u pulse`: a typo makes pulse fall back to the
  defaults.

## How it works

```mermaid
flowchart LR
    panel["Bar panel (QML)"] <-->|"$XDG_RUNTIME_DIR/pulse.sock"| daemon["pulse daemon"]
    cli["pulse CLI"] <--> daemon
    daemon -->|"CPU, memory, programs"| proc["/proc"]
    daemon -->|"graphics cards"| drm["/sys/class/drm"]
```

- **`pulse.service`** runs `pulse daemon` as your user. Once a second it
  reads `/proc/stat`, `/proc/meminfo`, `/proc/loadavg`, every process's
  `stat` and `statm`, and each graphics card's files, works out the
  percentages since the last reading, and sends them with two minutes of
  history to every connected client. It sends every second even when
  nothing changed: that steady beat is how the panel tells a quiet machine
  from a stuck service. It uses well under 1% of one core.
- **The bar panel** keeps one connection to the socket and never polls, and
  sends nothing back. The CLI connects, takes the first state the daemon
  sends, and prints it. The socket works as in every plugin
  (`common/src/socket.rs`); pulse's messages are described in
  `src/protocol.rs`.
- **Card names** come from the PCI ID list `lspci` uses,
  `/usr/share/hwdata/pci.ids`, read once at start.

| File | What's in it |
|---|---|
| `src/cpu.rs` | The CPU's and each core's load, and the load average |
| `src/memory.rs` | Memory and swap |
| `src/gpu.rs` | Finding the graphics cards, their names, and reading them |
| `src/procs.rs` | Reading every process, and the busiest programs |
| `src/history.rs` | The last two minutes of a figure |
| `src/sampler.rs` | One reading of everything, measured from the last |
| `src/daemon.rs` | The service: reading once a second and the socket |
| `src/protocol.rs` | The JSON messages on the socket |
| `src/config.rs` | The TOML config |
| `src/cli.rs` | The CLI |
| `src/testing.rs` | Test helper: a process in a fake `/proc` |
| `../common/` | What the plugins share: paths, sysfs, the theme's colors, the TOML config and state files, test helpers |
| `plugin/` | The bar panel: `Panel.qml`, `Service.qml`, `Graph.qml`, strings in `i18n/`; `bin/install` adds the shared parts from `common/qml/` |
| `systemd/` | The user service |
| `pulse.toml` | The config template `bin/install` copies |

## Develop

```bash
cargo test          # parsing, percentages, the top lists, config, daemon (against fake /proc and /sys)
cargo clippy --all-targets
bin/install         # then omarchy-restart-shell if the panel changed
bin/install-panel   # the panel alone, then omarchy-restart-shell
```

The tests never read the real machine: every reader is tested against
folders of plain files laid out like `/proc` and `/sys`.

Translations go in `plugin/i18n/<code>.json`, one per Omarchy language code,
with the same keys as `en.json`. A missing string falls back to English.

## License

MIT. See [LICENSE](../LICENSE) at the repo's root.
