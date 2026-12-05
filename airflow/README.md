# airflow

Your machine's temperatures and fan speeds in the Omarchy bar, and fan
profiles for the fans you choose.

- **The CPU temperature in the bar**, as a number. It keeps the bar's own
  color until the CPU warms up, then turns the theme's yellow at 65°C and its
  red at 85°C.
- **A word for the warmth**: Chilly, Cool, Warm, Toasty or Boiling, in the
  panel and the bar's tooltip.
- **Every reading in its panel**, by the part it measures: CPU, GPU,
  motherboard, memory, drives, and all the fans together.
- **Fan profiles**: BIOS, Quiet, Balanced, Performance or Full, picked in the
  panel or from the terminal, for the fans you list. Off until you turn it
  on; until then the BIOS runs every fan.
- **Never stale without saying so.** If the readings stop, the number dims
  and the panel says why.

Reading works on any machine. Setting fan speeds works on MSI boards with
the NCT6687D fan chip, through the driver `bin/install` adds.

## Install

You need Rust, which Omarchy installs with:

```bash
omarchy install dev-env rust
```

Then, from this folder, as yourself (not with sudo; it asks for your
password when it needs it):

```bash
bin/install
```

That builds airflow, runs its tests, and installs it for your user:

| What | Where |
|---|---|
| The daemon and CLI | `~/.local/bin/airflow` |
| A user service, started at login | `~/.config/systemd/user/airflow.service` |
| The bar panel | `~/.config/omarchy/plugins/airflow/` |
| The config, only if you have none | `~/.config/airflow/airflow.toml` |

**MSI boards** run their fans from a Nuvoton NCT6687D chip, which the kernel's
own driver can't read or drive properly. On an MSI board, `bin/install` also
sets up, with sudo:

| What | Where |
|---|---|
| The [nct6687d](https://github.com/Fred78290/nct6687d) driver from the AUR, rebuilt by DKMS on every kernel update, loaded at boot | `/etc/modules-load.d/airflow.conf` |
| The driver's option for newer MSI boards, whose case fans are set through a 7-point curve | `/etc/modprobe.d/airflow.conf` |
| An `airflow` group with you in it, which may set fan speeds on that chip and nothing else | `/etc/udev/rules.d/90-airflow.rules` |

Log out and back in (or restart) after the first install, so your session
and the service pick up the `airflow` group. On other boards, airflow reads
the sensor drivers Linux already has, and doesn't set fan speeds.

The first install puts the widget right after the tray. Move
it with `omarchy bar move airflow.panel --after <widget>` (or `--section`,
`--index`), and later installs leave it where you put it.

Run `bin/install` again after any change. If the panel changed, restart the
shell with `omarchy-restart-shell` to load it: a running panel keeps its old
code until then. After a change to the panel alone, `bin/install-panel` is
enough: it skips the build and the service (`mise run panels airflow` from the
repo's root also restarts the shell).

To remove it all, run `bin/uninstall`. It hands every fan back to the BIOS,
then removes the driver, its files, the udev rule and the group too. Your
config is kept. To only take the widget off the bar, run
`omarchy plugin disable airflow.panel`.

## Use

Click the number to open the panel.

| Key | Does |
|---|---|
| Left / Right or `h` `l` | Move between the fan profiles |
| Enter or Space | Pick the profile |
| `1` – `5` | Pick BIOS, Quiet, Balanced, Performance or Full |
| Up / Down or `j` `k` | Scroll, when the panel is taller than the screen |
| Tab | Move to the next bar panel |
| Esc | Close |

The profiles show once fan control is on in the config. Each fan airflow
drives shows what it's doing and what airflow set it to, such as
`754 RPM · 30%`.

A graphics card fan that reads **Idle** is stopped on purpose: AMD and most
other cards turn their fans off until they warm up.

### From the terminal

```bash
airflow status            # Cool · CPU 42°C · GPU 26°C · 3 fans, 651–854 RPM
airflow sensors           # every reading, by part, and what fan control is doing
airflow status --json     # the full state, for scripts
airflow profile           # the profile in use
airflow profile quiet     # pick one: bios, quiet, balanced, performance, full
airflow release           # hand every driven fan back to the BIOS now
```

`status` and `sensors` ask the service. When it isn't running, or has
stopped sending fresh readings, they read the sensors themselves, so they
always answer. The profile you pick is kept in
`~/.local/state/airflow/settings.toml`, across logins.

## Fan control

airflow only drives the fans you list, and only once you turn it on. Before
you do, check this board's fans can be driven:

1. `cargo run --example probe` from this folder. It changes nothing, and
   shows each fan header, whether the driver is set up, and whether your
   login may set fan speeds.
2. `cargo run --example fantest -- "System fan 2"`. In about 40 seconds it
   speeds that one fan up and hands it back, then checks the driver's safety
   timer hands it back by itself. It only ever speeds the fan up.
3. Set `mode = "dry-run"` in the config and pick a profile. airflow works out
   the speeds it would set and logs them (`journalctl --user -fu airflow`),
   and sets nothing.
4. Set `mode = "on"`.

### The profiles

Every fan follows the hotter of the CPU and the GPU:

| Profile | 40°C | 50°C | 60°C | 70°C | 80°C |
|---|---|---|---|---|---|
| Quiet | 25% | 28% | 35% | 50% | 75% |
| Balanced | 30% | 37% | 48% | 65% | 88% |
| Performance | 45% | 55% | 68% | 88% | 100% |
| Full | 100% | 100% | 100% | 100% | 100% |

**BIOS** hands every fan back to the BIOS's own curves, and is where airflow
starts.

- **Never below `min`**, 25% unless you change it.
- **Faster at once, slower gently.** A fan speeds up as soon as it's
  warmer; it slows only once the temperature has dropped 3°C below where
  its speed was set, then by 1% a second, so it doesn't surge up and down.
  Picking another profile goes straight to that profile's speeds.
- **Full when in doubt.** With no CPU reading, or at 90°C or more on the CPU
  or the GPU, every fan airflow drives runs at 100%, whatever the profile.
- The fan chip ramps a fan to a new speed by itself, a couple of percent a
  second, so a big change takes half a minute to be heard in full.

### What keeps it safe

- **The driver's safety timer.** While airflow drives fans it renews the
  nct6687 driver's timer every second. If airflow hangs, crashes or is
  killed, the driver hands the fans back to the BIOS within 10 seconds by
  itself.
- **Handing back when the service stops.** systemd runs `airflow release`
  whenever the service stops, told to or crashed. Shutting down hands the
  fans back the same way.
- **Handing back on any trouble.** If a write fails or a fan can't be found,
  airflow hands every fan back, says why in the panel and the log, and tries
  again 30 seconds later. A broken config means control is off.
- **Sleep.** After the machine wakes, airflow sets every fan again. It also
  sets them again every 30 seconds, since it can't read back what speed the
  chip was given.
- **Only what you list.** Every other fan, the CPU's included unless you
  list it, stays on the BIOS. Leaving the CPU fan out means the CPU is
  cooled by the BIOS's curve whatever happens to airflow.

## Config

`~/.config/airflow/airflow.toml`:

```toml
# The CPU temperature (°C) where the number in the bar turns the theme's
# yellow, then red. Yellow has to be below red.
warm = 65
hot = 85

[control]
# What airflow does with your fans:
#   "off"      only reads them; the BIOS runs every fan.
#   "dry-run"  works out the speeds it would set and logs them, but sets
#              nothing. Watch it with: journalctl --user -fu airflow
#   "on"       sets the speeds of the fans listed below.
mode = "off"
# The fans airflow may drive, by the names `airflow sensors` shows, such
# as ["System fan 2", "System fan 3"]. Every other fan stays on the BIOS.
fans = []
# The slowest airflow ever runs them, in percent.
min = 25
```

airflow picks up changes within a second. A setting left out takes its
default. A file that isn't valid TOML, a misspelled setting, or values that
don't make sense together (yellow at or above red, outside 30–110°C, a
minimum outside 0–100%) give the defaults, and the service's log says what
was wrong. The defaults drive no fan.

The words follow the same points: **Toasty** from yellow, **Boiling** from
red, **Warm** in the 10°C just below yellow, **Chilly** under 40°C, and
**Cool** in between.

## Troubleshooting

- **The number shows `–°`, or the panel says the service isn't running.**
  Start it with `systemctl --user start airflow`. Its log is
  `journalctl --user -u airflow`.
- **The panel says the readings stopped.** The service is running but hasn't
  sent anything for a few seconds. Its log should say why; restarting it with
  `systemctl --user restart airflow` usually helps.
- **There's no Motherboard group, or no case fans.** The board's fan chip
  needs a driver. On an MSI board, run `bin/install`, which adds it. Check it
  loaded with `cargo run --example probe`.
- **The panel shows no fan profiles.** Fan control is off: set `mode` in the
  `[control]` table of the config.
- **"airflow may not write …"** Your login doesn't have the `airflow` group
  yet. Run `bin/install`, then log out and back in.
- **"no fan called …"** A name in `fans` doesn't match the fan chip. Use the
  names under Fans in `airflow sensors`.
- **A fan stays at a speed after airflow stopped.** Run `airflow release`.
  The driver's safety timer would hand it back within 10 seconds anyway.
- **A config change does nothing.** Look for a warning in
  `journalctl --user -u airflow`: a typo makes airflow fall back to the
  defaults.
- **To see everything airflow can see**, run `cargo run --example probe`.

## How it works

```mermaid
flowchart LR
    panel["Bar panel (QML)"] <-->|"$XDG_RUNTIME_DIR/airflow.sock"| daemon["airflow daemon"]
    cli["airflow CLI"] <--> daemon
    daemon -->|readings| hwmon["/sys/class/hwmon"]
    daemon -->|"speeds, safety timer"| chip["nct6687 fan chip"]
```

- **`airflow.service`** runs `airflow daemon` as your user. Once a second it
  reads every sensor chip under `/sys/class/hwmon`, the config, and the
  theme's yellow and red from `~/.local/state/omarchy/current/theme/colors.toml`,
  works out each listed fan's speed and sets it, then sends the readings
  and what control is doing to every connected client. It sends every second
  even when nothing changed: that steady beat is how the panel tells a quiet
  machine from a stuck service.
- **The bar panel** keeps one connection to the socket and never polls. Its
  profile buttons send `profile <name>` on the same socket. The CLI connects,
  takes the first state the daemon sends, and prints it, or sends a command
  and prints the state its reply carries, with the fans already at the new
  profile. The socket works as in every plugin (`common/src/socket.rs`);
  airflow's messages are described in `src/protocol.rs`.
- **Setting a fan** writes the nct6687 driver's files: `pwmN_enable` (1 for
  airflow, 2 for the BIOS), `pwmN` (the speed) and `fan_control_watchdog`
  (the safety timer). The udev rule lets the `airflow` group write those and
  nothing else.
- If the service crashes, systemd hands the fans back, then restarts it after
  2 seconds, backing off to once a minute if it keeps failing.

| File | What's in it |
|---|---|
| `src/hwmon.rs` | Finding the sensor chips and reading them |
| `src/groups.rs` | Grouping readings by part, and the names people see |
| `src/feel.rs` | The word for the warmth |
| `src/control.rs` | The profiles, and the rules that turn temperatures into fan speeds |
| `src/controller.rs` | Driving the fans each second, the dry run, and handing back |
| `src/fanchip.rs` | Writing to the fan chip and its safety timer |
| `src/daemon.rs` | The service: reading once a second, the socket, commands, sleep |
| `src/protocol.rs` | The JSON messages on the socket |
| `src/config.rs` | The TOML config |
| `src/settings.rs` | The profile picked, kept across logins |
| `src/cli.rs` | The CLI |
| `src/testing.rs` | Test helper: a fake fan chip |
| `../common/` | What the plugins share: paths, sysfs, the theme's colors, the TOML config and state files, test helpers |
| `plugin/` | The bar panel: `Panel.qml`, `Service.qml`, strings in `i18n/`; `bin/install` adds the shared parts from `common/qml/` |
| `systemd/` | The user service |
| `udev/` | The rule that lets the `airflow` group set fan speeds |
| `examples/` | `probe` and `fantest` |
| `airflow.toml` | The config template `bin/install` copies |

## Develop

```bash
cargo test          # readings, grouping, profiles, the controller and fan chip (against fake files), config, daemon
cargo clippy --all-targets
bin/install         # then omarchy-restart-shell if the panel changed
bin/install-panel   # the panel alone, then omarchy-restart-shell
```

The tests never touch real hardware: the sensor reader and the fan chip are
tested against folders of plain files laid out like `/sys/class/hwmon`.

Translations go in `plugin/i18n/<code>.json`, one per Omarchy language code,
with the same keys as `en.json`. A missing string falls back to English.

## License

MIT. See [LICENSE](../LICENSE) at the repo's root.
