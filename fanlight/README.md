# fanlight

Fade your PC's fan lights through your Omarchy theme's colors, or hold one,
from a fan icon in the bar.

![The fan lights panel open under its bar icon, cycling through Tokyo Night's colors](docs/screenshot.png)

- **Cycle** fades through the theme's red, orange, yellow, green, cyan, blue
  and magenta, round and round, at a pace you set.
- **Pick a color** to hold it. Click **Cycle** to go back to fading.
- **Turn the lights off** with the switch; turning them on resumes what they
  were doing.
- **Follows the theme.** Switch themes and the fans fade into the new
  palette. The selected tile is outlined in your window border color.
- The bar icon shows the color the fans are showing right now.

fanlight talks to the lights through [OpenRGB](https://openrgb.org), so it
works with whatever OpenRGB supports. It drives motherboard headers, coolers
and LED strips, and leaves keyboards, mice, RAM and GPUs alone.

## Install

You need Rust and OpenRGB, which Omarchy installs with:

```bash
omarchy install dev-env rust
omarchy pkg add openrgb
```

Then, from this folder, as yourself (not with sudo):

```bash
bin/install
```

That builds fanlight, runs its tests, and installs it for your user, with no
root needed:

| What | Where |
|---|---|
| The daemon and CLI | `~/.local/bin/fanlight` |
| Two user services, started at login | `~/.config/systemd/user/fanlight.service`, `fanlight-openrgb.service` |
| The bar panel | `~/.config/omarchy/plugins/fanlight/` |
| The config, only if you have none | `~/.config/fanlight/fanlight.toml` |

The first install puts the fan icon right after the tray in the bar. Move it
with `omarchy bar move fanlight.panel --after <widget>` (or `--section`,
`--index`), and later installs leave it where you put it. Run `bin/install` again after any change.

To remove it all, run `bin/uninstall`. Your settings are kept.

## Use

Click the fan icon to open the panel; right-click it to turn the lights on or
off.

| Key | Does |
|---|---|
| Arrows or `h` `j` `k` `l` | Move between the switch, the tiles and the fade slider |
| Enter or Space | Select the tile, or flip the switch |
| Left / Right on the slider | Fade a second slower or faster |
| `c` | Cycle |
| `1` – `7` | Hold red, orange, yellow, green, cyan, blue or magenta |
| `o` | Turn the lights on or off |
| `+` / `-` | Fade a second slower or faster |
| Tab | Move to the next bar panel |
| Esc | Close |

**Fade time** is how long each color takes to blend into the next while
cycling, from 1 to 60 seconds. It defaults to 6.

### From the terminal

The same controls work from a shell, and from scripts or keybindings:

```bash
fanlight status            # what the fans are doing
fanlight cycle             # fade through the theme's colors
fanlight color blue        # hold one: red, orange, yellow, green, cyan, blue, magenta
fanlight interval 8        # seconds each color takes to fade into the next
fanlight off               # also: on, toggle
fanlight status --json     # the full state, for scripts
```

Each command exits 0 on success, or prints the problem to stderr and exits 1.

## Settings

What you pick in the panel or with the commands above is saved as you pick
it, in `~/.local/state/fanlight/settings.toml`:

```toml
power = true
mode = "cycle"
color = "blue"
interval = 6.0
```

You can edit it by hand while the service is stopped. A missing or
out-of-range value takes its default, so a bad edit never leaves the fans
dark.

## Config

Settings you set once by hand are in `~/.config/fanlight/fanlight.toml`,
which `bin/install` creates when you have none:

```toml
# How strongly the theme's colors are saturated on the fans, 0 to 1.
vivid = 1.0
# LEDs to give a header OpenRGB reports as having none, 1 to 1000.
leds = 120
# Where OpenRGB's server listens.
openrgb = "127.0.0.1:6742"
```

fanlight picks up changes within a second; a new `leds` or `openrgb`
reconnects to OpenRGB. A setting left out takes its default. A file that
isn't valid TOML, or a misspelled setting, gives the defaults, and a value
out of range resets only itself; the service's log says what was wrong.

**`vivid`** is there because themes choose soft colors that look good on a
dark screen, but an LED makes a soft color by adding white light, so theme
colors look washed out on fans. At the default of 1, fanlight removes that
white and keeps each color's hue, so Tokyo Night's pink-red `#f7768e`
reaches the fans as `#f7002e`. The panel still shows the theme's own colors.

**`leds`** matters only for a header OpenRGB has never been told the length
of: fanlight sizes it to this many LEDs. Every LED shows the same color, so
LEDs past the end of a strip are simply unused. Headers you've sized in the
OpenRGB app keep your size.

**`openrgb`** is where `fanlight-openrgb.service` runs OpenRGB's server.
Point it at a server you run yourself, and fanlight connects there instead.


## Troubleshooting

Start with `fanlight status`. It names the problem when there is one, and the
panel shows the same message under the slider.

- **"Can't reach OpenRGB's server".** Start it with
  `systemctl --user start fanlight-openrgb`, and check its log with
  `journalctl --user -u fanlight-openrgb`. Only one program can hold OpenRGB's
  port, so if the OpenRGB app is set to start its own server, the service
  can't start; turn the app's server off. Opening the OpenRGB app while the
  service runs is fine: it connects to the service's server.
- **"The fanlight service isn't running".** Start it with
  `systemctl --user start fanlight`. Its log is
  `journalctl --user -u fanlight`.
- **Some fans stay dark.** OpenRGB has to know how many LEDs sit on each
  header. Headers it reports as having none get `leds` from the config,
  120 unless you change it, which covers most fan chains since every LED
  shows the same color. If you've sized a header in
  the OpenRGB app, fanlight keeps your size; make it big enough for every fan
  on that header.
- **The fans go dark after sleep.** Suspend and hibernate reset the lighting
  controller, and OpenRGB doesn't notice, so its colors go nowhere. fanlight
  watches for the wake and restarts `fanlight-openrgb` to bring the lights
  back; it takes a few seconds. If you point `openrgb` in the config at
  another server, restart that server after waking instead.
- **Nothing lights at all.** Run `cargo run --example probe` to list what
  OpenRGB can see and which devices fanlight would drive, then
  `cargo run --release --example lighttest` to show blue, red, a fade, and
  off.

## How it works

```
 bar panel (QML) ──┐
                   ├── Unix socket ── fanlight daemon ── TCP ── OpenRGB server ── USB/I2C ── fans
 fanlight CLI ─────┘   $XDG_RUNTIME_DIR/fanlight.sock      127.0.0.1:6742
```

- **`fanlight-openrgb.service`** runs OpenRGB's server with no window. It
  holds the devices; its udev rules give your user access.
- **`fanlight.service`** runs `fanlight daemon`. It reads the palette from
  `~/.local/state/omarchy/current/theme/colors.toml` each second and asks
  Hyprland for the border color, works out the color for this instant, and
  sends it to OpenRGB in Direct mode, the mode meant for software that
  updates many times a second. It sends 30 frames a second while the color
  moves, and nothing while it holds still.
- **The bar panel** keeps one connection to the daemon's socket. The daemon
  pushes its state when anything changes, and the current color five times a
  second while fading, so the panel never polls. The CLI sends one command on
  the same socket and prints the reply. The messages are listed in
  `src/protocol.rs`.

| File | What's in it |
|---|---|
| `src/engine.rs` | The fade: cycle, hold, off, and smooth changes between them |
| `src/openrgb.rs` | A small client for OpenRGB's network protocol |
| `src/daemon.rs` | The service: frames, the socket, the theme watch |
| `src/protocol.rs` | The JSON messages on the socket |
| `src/settings.rs` | The saved choices: power, mode, color, fade time |
| `src/config.rs` | The TOML config: vivid, LEDs, the OpenRGB address |
| `src/paths.rs` | Where fanlight keeps things: the config, state and runtime folders |
| `src/theme.rs` | Reading the theme's colors and Hyprland's border |
| `src/color.rs` | Color math: blending and the vivid adjustment |
| `src/cli.rs` | The CLI |
| `plugin/` | The bar panel: `Panel.qml`, `Service.qml`, strings in `i18n/` |
| `systemd/` | The two user services |

## Develop

```bash
cargo test          # the engine, protocol, settings and an OpenRGB stand-in
cargo clippy --all-targets
bin/install         # then try it in the bar
```

After changing the panel, run `bin/install` and then `omarchy-restart-shell`:
the shell notices the installed files change, but a running panel keeps its
old code until the shell restarts.

Translations go in `plugin/i18n/<code>.json`, one per Omarchy language code,
with the same keys as `en.json`. A missing string falls back to English.

## License

MIT. See [LICENSE](LICENSE).
