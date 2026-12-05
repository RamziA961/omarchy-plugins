# shellcheck shell=bash
# The install and uninstall steps every plugin shares. Each plugin's
# bin/install and bin/uninstall set `name` and source this, then call the
# steps they need in order; anything a plugin needs beyond these, such as
# airflow's fan chip driver, stays in its own script.
#
# Everything goes in for the user running it, so nothing here needs root:
#   ~/.local/bin/<name>                   the daemon and CLI
#   ~/.config/systemd/user/               its services
#   ~/.config/omarchy/plugins/<name>/     the bar panel, with common/qml/
#   ~/.config/<name>/<name>.toml          the config, only if there's none
#
# Plugins don't know about each other: each one's widget goes beside the
# tray the first time, and stays wherever it's moved to after that.

: "${name:?set name before sourcing common/install.sh}"

plugin_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/$name
bin_dir="$HOME/.local/bin"
unit_dir="$HOME/.config/systemd/user"
panel_dir="$HOME/.config/omarchy/plugins/$name"
config_home="${XDG_CONFIG_HOME:-$HOME/.config}"
# For the scripts that source this, to say where settings are kept.
# shellcheck disable=SC2034
state_home="${XDG_STATE_HOME:-$HOME/.local/state}"

say() { echo "$name: $*"; }
die() { echo "$name: $*" >&2; exit 1; }

# Under sudo, $HOME and the user services would be root's.
refuse_root() {
  [[ $EUID -ne 0 ]] || die "run this as yourself, without sudo; it asks for your password if it needs it"
}

# A shell that didn't read your profile may not have Rust on its PATH.
find_cargo() {
  if ! command -v cargo >/dev/null && [[ -x $HOME/.cargo/bin/cargo ]]; then
    PATH="$HOME/.cargo/bin:$PATH"
  fi
  if ! command -v cargo >/dev/null && command -v mise >/dev/null; then
    eval "$(mise env -s bash)"
  fi
  command -v cargo >/dev/null || die "cargo not found; install Rust first: omarchy install dev-env rust"
}

# Build and test before touching anything, so a broken build changes
# nothing.
build() {
  find_cargo
  (cd "$plugin_root" && cargo build --release --locked && cargo test --release --locked --quiet)
}

# The config is the user's from here on: copy the template only when
# there's no config yet, so reinstalling never undoes their edits.
install_config() {
  local file="$config_home/$name/$name.toml"
  if [[ ! -e $file ]]; then
    install -Dm644 "$plugin_root/$name.toml" "$file"
    say "wrote $file"
  fi
}

install_binary() {
  install -Dm755 "$plugin_root/../target/release/$name" "$bin_dir/$name"
}

# The service files in the plugin's systemd/ folder.
install_units() {
  install -Dm644 -t "$unit_dir" "$plugin_root"/systemd/*.service
  systemctl --user daemon-reload
}

# Replaces the panel folder whole, so files removed here don't linger, but
# only a folder that is ours. The shared QML goes beside the plugin's own,
# since a plugin can't import from a sibling folder.
install_panel() {
  if [[ -e $panel_dir && ! -f $panel_dir/manifest.json ]]; then
    die "$panel_dir exists and isn't a $name plugin; leaving it alone"
  fi
  local shared
  for shared in "$plugin_root"/../common/qml/*.qml "$plugin_root"/../common/qml/link-i18n; do
    [[ ! -e $plugin_root/plugin/$(basename "$shared") ]] \
      || die "plugin/$(basename "$shared") has the name of a file in common/qml"
  done
  rm -rf "$panel_dir"
  mkdir -p "$panel_dir"
  cp -R "$plugin_root"/plugin/. "$panel_dir/"
  cp "$plugin_root"/../common/qml/*.qml "$panel_dir/"
  cp -R "$plugin_root"/../common/qml/link-i18n "$panel_dir/"
}

# Enables the plugin's service and restarts it on the new binary.
start_service() {
  systemctl --user enable "$name.service"
  systemctl --user restart "$name.service"
}

# Puts the widget beside the tray the first time; later runs leave it
# wherever it has been moved to.
place_widget() {
  local id="$name.panel" shell_json="$HOME/.config/omarchy/shell.json"
  omarchy-shell shell rescanPlugins >/dev/null
  # The shell rescans in the background, so wait until it knows the plugin
  # before placing it. (A [[ ]] match, not `| grep -q`, which fails under
  # pipefail when grep stops reading early.)
  local _
  for _ in $(seq 1 20); do
    [[ $(omarchy-shell shell listPlugins 2>/dev/null) == *"\"id\":\"$id\""* ]] && break
    sleep 0.5
  done
  if ! grep -q "\"$id\"" "$shell_json" 2>/dev/null; then
    omarchy plugin enable "$id" --after omarchy.tray
  fi
}

# The last line of an install: what the plugin sees right now.
installed() {
  say "installed. $("$bin_dir/$name" status 2>&1 | head -1 || true)"
}

# Takes the widget out of the bar and removes the panel: what
# install_panel and place_widget put in.
remove_panel() {
  omarchy plugin disable "$name.panel" 2>/dev/null || true
  if [[ -f $panel_dir/manifest.json ]]; then
    rm -rf "$panel_dir"
  fi
}

# Takes out what the other steps put in: the services named and the
# binary. bin/uninstall-panel takes out the panel. The config and saved
# state stay, in case the plugin comes back.
remove_user_parts() {
  local units=("$@")
  systemctl --user disable --now "${units[@]}" 2>/dev/null || true
  rm -f "$bin_dir/$name"
  local unit
  for unit in "${units[@]}"; do rm -f "$unit_dir/$unit"; done
  systemctl --user daemon-reload
}
