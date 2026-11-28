# airflow

Your machine's temperatures and fan speeds, from the Omarchy bar.

- **The CPU temperature in the bar**, as a number. It keeps the bar's own
  color until the CPU warms up, then turns the theme's yellow at 65°C and its
  red at 85°C.
- **A word for the warmth**: Chilly, Cool, Warm, Toasty or Boiling, in the
  panel and the bar's tooltip.
- **Every reading in its panel**, by the part it measures: CPU, GPU,
  motherboard, memory, drives, and all the fans together.
- **Never stale without saying so.** If the readings stop, the number dims
  and the panel says why.

airflow only reads sensors. Your fans keep running on the BIOS's curves.

## Install

You need Rust, which Omarchy installs with:

```bash
omarchy install dev-env rust
```

Then, from this folder:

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
own driver can't read properly. On an MSI board, `bin/install` also adds the
[nct6687d](https://github.com/Fred78290/nct6687d) driver from the AUR (DKMS
rebuilds it on every kernel update) and has it load at boot. That step
asks for your password once. On other boards, airflow uses the sensor
drivers Linux already has.

The first install puts the widget beside fanlight's, or after the tray. Move
it with `omarchy bar move airflow.panel --after <widget>` (or `--section`,
`--index`), and later installs leave it where you put it.

Run `bin/install` again after any change. If the panel changed, restart the
shell with `omarchy-restart-shell` to load it: a running panel keeps its old
code until then.

To remove it all, run `bin/uninstall`. It hands every fan back to the BIOS,
then removes the driver and its boot config too. Your config is kept. To only
take the widget off the bar, run `omarchy plugin disable airflow.panel`.

## Use

Click the number to open the panel.

| Key | Does |
|---|---|
| Up / Down or `j` `k` | Scroll, when the list is taller than the panel |
| Tab | Move to the next bar panel |
| Esc | Close |

A graphics card fan that reads **Idle** is stopped on purpose: AMD and most
other cards turn their fans off until they warm up.

### From the terminal

```bash
airflow status            # Cool · CPU 42°C · GPU 26°C · 3 fans, 651–854 RPM
airflow sensors           # every reading, by part
airflow status --json     # the full state, for scripts
```

These ask the service. When it isn't running, or has stopped sending fresh
readings, they read the sensors themselves, so they always answer.

## Config

`~/.config/airflow/airflow.toml`:

```toml
# The CPU temperature (°C) where the number in the bar turns the theme's
# yellow, then red. Yellow has to be below red.
warm = 65
hot = 85
```

airflow picks up changes within a second. A setting left out takes its
default. A file that isn't valid TOML, a misspelled setting, or values that
don't make sense together (yellow at or above red, or outside 30–110°C) give
the defaults, and the service's log says what was wrong.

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
  loaded with `airflow sensors` or `ls /sys/class/hwmon/*/name`.
- **A config change does nothing.** Look for a warning in
  `journalctl --user -u airflow`: a typo makes airflow fall back to the
  defaults.
- **To see everything airflow can see**, run `cargo run --example probe`
  from this folder. It changes nothing. It lists every sensor chip with its
  raw labels and which ones airflow reads, and for the motherboard's fan
  chip each header's mode and speed, the safety timer, the driver's fan
  layout, airflow's system files, and whether this login may set fan
  speeds.
- **To check a fan can be driven at all** before turning fan control on,
  run `cargo run --example fantest -- "System fan 2"`. In about 40 seconds
  it speeds that one fan up, hands it back, then lets the driver's safety
  timer hand it back by itself, and says whether each worked. It only
  ever speeds the fan up, and hands it back however it ends.

## How it works

```
 bar panel (QML) ──┐
                   ├── Unix socket ── airflow daemon ── /sys/class/hwmon
 airflow CLI ──────┘   $XDG_RUNTIME_DIR/airflow.sock
```

- **`airflow.service`** runs `airflow daemon` as your user. Once a second it
  reads every sensor chip under `/sys/class/hwmon`, the config, and the
  theme's yellow and red from `~/.local/state/omarchy/current/theme/colors.toml`.
  It groups the readings by part and sends them to every connected client.
  It sends every second even when nothing changed: that steady beat is how
  the panel tells a quiet machine from a stuck service.
- **The bar panel** keeps one connection to the socket and never polls. The
  CLI connects, takes the first state the daemon sends, and prints it. The
  messages are described in `src/protocol.rs`.
- If the service crashes, systemd restarts it after 2 seconds, backing off to
  once a minute if it keeps failing.

| File | What's in it |
|---|---|
| `src/hwmon.rs` | Finding the sensor chips and reading them |
| `src/groups.rs` | Grouping readings by part, and the names people see |
| `src/feel.rs` | The word for the warmth |
| `src/daemon.rs` | The service: reading once a second, the socket |
| `src/protocol.rs` | The JSON messages on the socket |
| `src/config.rs` | The TOML config |
| `src/theme.rs` | Reading the theme's yellow and red |
| `src/cli.rs` | The CLI |
| `plugin/` | The bar panel: `Panel.qml`, `Service.qml`, strings in `i18n/` |
| `systemd/` | The user service |
| `airflow.toml` | The config template `bin/install` copies |

## Develop

```bash
cargo test          # the sensor reader (against a fake /sys), grouping, config, theme, daemon
cargo clippy --all-targets
bin/install         # then omarchy-restart-shell if the panel changed
```

Translations go in `plugin/i18n/<code>.json`, one per Omarchy language code,
with the same keys as `en.json`. A missing string falls back to English.

## License

MIT. See [LICENSE](LICENSE).
