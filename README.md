# omarchy-plugins

Bar widgets for [Omarchy](https://omarchy.org) that look after the
machine's hardware. Each is a panel in the bar backed by a small service of
its own, with a CLI that answers from the terminal.

| Plugin | What it does |
|---|---|
| [**halo**](halo/) | Fades your fan lights through the Omarchy theme's colors, or holds one, through [OpenRGB](https://openrgb.org) |
| [**airflow**](airflow/) | Your temperatures and fan speeds in the bar, and fan profiles (Quiet, Balanced, Performance, Full) for the fans you choose |
| [**pulse**](pulse/) | How hard the machine is working: a graph of the CPU's load in the bar, and the CPU, memory, graphics cards and busiest programs in its panel |

![halo's panel open under its bar icon, cycling through Tokyo Night's colors](halo/docs/screenshot.png)

## Install

Each plugin installs on its own, so take only the ones you want. You need
Rust, which Omarchy installs with:

```bash
omarchy install dev-env rust
```

Then run the plugin's own install script, as yourself (not with sudo):

```bash
pulse/bin/install
airflow/bin/install    # on MSI boards, also sets up the fan chip driver, with sudo
halo/bin/install       # also needs OpenRGB; see halo's README
```

Each script builds and tests its plugin, installs the CLI to
`~/.local/bin`, starts its user service, and puts the widget in the bar.
Run it again after any change. `bin/uninstall` takes it all away and keeps
your config. `bin/install-panel` and `bin/uninstall-panel` do only the bar
panel. The plugins' own READMEs cover using, configuring and
troubleshooting each.

## How they're built

Every plugin follows the same shape:

```mermaid
flowchart LR
    panel["Bar panel (QML)"] <-->|"$XDG_RUNTIME_DIR/#lt;plugin#gt;.sock"| daemon["#lt;plugin#gt; daemon"]
    cli["#lt;plugin#gt; CLI"] <--> daemon
    daemon <--> hw["What it reads or drives:<br/>/proc, /sys, OpenRGB"]
```

- **A Rust daemon**, run by a systemd user service, does the work and sends
  its state to every connected client as one line of JSON. The panel keeps
  one connection open and never polls; the CLI connects, reads, and prints.
- **The config** is `~/.config/<plugin>/<plugin>.toml`, for editing by
  hand. The daemon picks up changes within a second. A misspelled setting
  is reported in the service's log, and a broken file gives the defaults.
- **What you pick in the panel** (a profile, a color) is saved in
  `~/.local/state/<plugin>/settings.toml`, across logins.
- **Colors follow the theme.** The daemons read the current Omarchy theme's
  `colors.toml`, so the panels turn the theme's own yellow and red.

They're kept apart on purpose: each has its own service, so one crashing
doesn't take the others with it, and airflow's fan control answers only to
its own process.

## Layout

The repo is one Cargo workspace. The plugins share what isn't their own
through `common`.

| Folder | What's in it |
|---|---|
| `airflow/`, `halo/`, `pulse/` | Each plugin: its Rust crate, `plugin/` (the bar panel), `systemd/`, `bin/install` and `bin/uninstall`, `bin/install-panel` and `bin/uninstall-panel` for the panel alone, its config template and README |
| `common/` | What the plugins share: paths, sysfs, the theme's colors, the TOML config and state files, the socket and test helpers in Rust; the panel's frame, header, reading rows and daemon connection in `qml/`; and the install steps in `install.sh`. See [its README](common/README.md) |
| `TODO.md` | Open work for every plugin |

## Develop

Rust comes from rustup, at the version [rust-toolchain.toml](rust-toolchain.toml)
pins; cargo installs it the first time it runs. The repo's checks and the
tools they need are in [mise.toml](mise.toml):

```bash
mise trust && mise install                  # once: the tools, and a pre-push hook
mise run check                              # everything CI checks, and qmllint on the panels
mise run fix                                # format, and apply clippy's fixes
mise tasks                                  # the rest
```

The pre-push hook ([lefthook.yml](lefthook.yml)) runs formatting and
clippy before every push, and qmllint when a push changes a panel. CI
can't lint the panels, since they import the Omarchy shell's own modules,
so `mise run check:qml` and the hook are where that happens. Skip the
hook once with `git push --no-verify`, or always with `LEFTHOOK=0`.

Or cargo on its own:

```bash
cargo test --workspace                      # every crate
cargo test -p pulse                         # one plugin (or `cargo test` in its folder)
cargo clippy --workspace --all-targets
cargo fmt --all
```

The tests never touch real hardware: the readers and the fan chip are
tested against folders of plain files laid out like `/proc` and `/sys`.
Everything builds into the `target/` folder at the root.

After changing a plugin, run its `bin/install` again, then
`omarchy-restart-shell` if its panel changed: a running panel keeps its old
code until then. For a change to the panels alone, `mise run panels`
installs them from this checkout and restarts the shell, with no build and
no sudo (`mise run panels pulse` for one).

## Contributing

`main` only changes through pull requests. Work on a branch, push it, and
open a pull request into `main`:

```bash
git switch -c my-change
# ...commit...
git push                                    # the first push sets up the branch on GitHub
gh pr create --fill                         # title and body from the commits
gh pr checks --watch                        # follow CI
gh pr merge --squash --delete-branch        # once CI passes
```

[CI](.github/workflows/ci.yml) runs on every pull request, and on `main`
after each merge:

- formatting, clippy and the tests, with warnings as errors, on the Rust
  that `rust-toolchain.toml` pins;
- shellcheck on the install scripts, a check that the plugins' JSON files
  parse, and one that every string the panels ask for is in their
  translation catalog, and every catalog string is used;
- `cargo-deny` on the dependencies: known vulnerabilities, yanked
  versions, licenses and sources, as [deny.toml](deny.toml) sets.

A pull request can merge only when it passes. The advisories are also
checked every Monday, since a new one can name a dependency without
anything changing here, and Renovate ([its config](.github/renovate.jsonc))
opens a pull request each week with any updates to the Cargo dependencies,
the workflows' actions, the tools in `mise.toml` and the pinned Rust.

CI's jobs run `mise.toml`'s `check:rust`, `check:scripts` and `check:deps`
tasks, so `mise run check` before pushing runs what CI will, and lints
the panels as well.

## License

MIT, for every plugin. See [LICENSE](LICENSE).
