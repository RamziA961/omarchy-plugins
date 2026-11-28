import QtQuick
import Quickshell
import Quickshell.Io

// Holds one connection to the airflow daemon, which sends its whole state
// as soon as anyone connects and again after every reading, once a second.
// Nothing goes the other way. See airflow's src/protocol.rs.
Item {
  id: root

  readonly property string socketPath: {
    var runtime = Quickshell.env("XDG_RUNTIME_DIR")
    return runtime ? runtime + "/airflow.sock" : ""
  }

  // The daemon sends every second; three missed beats mean it's stuck.
  readonly property int staleAfterMs: 3000

  // True once a state message has arrived on the open connection.
  property bool ready: false
  readonly property bool connected: sock.connected && ready
  // Readings to trust: the daemon is up, has spoken lately, and what it
  // said was read just now.
  readonly property bool fresh: connected && !stale
  property bool stale: false
  property real heardAt: 0

  // NaN when there's no such sensor.
  property real cpu: NaN
  property real gpu: NaN
  // "chilly", "cool", "warm", "toasty" or "boiling"; empty without a CPU.
  property string feel: ""
  property var groups: []
  property real warm: 65
  property real hot: 85
  property color yellow: "#e0af68"
  property color red: "#f7768e"

  function _hex(v) { return /^#[0-9a-f]{6}$/i.test(String(v)) }
  function _temp(v) { return typeof v === "number" && isFinite(v) && v > -50 && v < 200 }
  function _text(v) { return String(v === undefined || v === null ? "" : v).slice(0, 64) }

  // Labels come from hardware, so they're kept as plain short strings, and
  // the lists are capped so a broken daemon can't flood the panel.
  function _groups(list) {
    if (!Array.isArray(list)) return []
    var parts = ["cpu", "gpu", "board", "memory", "drive", "fans"]
    return list.filter(function(c) {
      return c && parts.indexOf(c.part) >= 0
    }).slice(0, 8).map(function(c) {
      return {
        part: c.part,
        temps: (Array.isArray(c.temps) ? c.temps : []).filter(function(t) {
          return t && _temp(t.celsius)
        }).slice(0, 16).map(function(t) {
          return { label: _text(t.label), celsius: t.celsius }
        }),
        fans: (Array.isArray(c.fans) ? c.fans : []).filter(function(f) {
          return f && typeof f.rpm === "number" && isFinite(f.rpm) && f.rpm >= 0
        }).slice(0, 24).map(function(f) {
          return { label: _text(f.label), rpm: Math.round(f.rpm) }
        })
      }
    })
  }

  function apply(state) {
    cpu = _temp(state.cpu) ? state.cpu : NaN
    gpu = _temp(state.gpu) ? state.gpu : NaN
    groups = _groups(state.groups)
    var feels = ["chilly", "cool", "warm", "toasty", "boiling"]
    feel = feels.indexOf(state.feel) >= 0 ? state.feel : ""
    if (_temp(state.warm) && _temp(state.hot) && state.warm < state.hot) {
      warm = state.warm
      hot = state.hot
    }
    if (state.theme && _hex(state.theme.yellow)) yellow = state.theme.yellow
    if (state.theme && _hex(state.theme.red)) red = state.theme.red
    heardAt = Date.now()
    // A daemon stuck mid-reading still answers new clients with its last
    // state; its age gives that away. A clock set back reads as fresh.
    var age = Date.now() / 1000 - Number(state.read_at)
    stale = isFinite(age) && age * 1000 > staleAfterMs
    ready = true
  }

  function receive(line) {
    if (line.length > 262144) return
    var msg
    try { msg = JSON.parse(line) } catch (e) { return }
    if (msg && typeof msg === "object" && msg.type === "state") apply(msg)
  }

  Socket {
    id: sock
    path: root.socketPath
    connected: root.socketPath !== ""
    parser: SplitParser {
      onRead: function(line) { root.receive(line) }
    }
    onConnectedChanged: if (!connected) {
      root.ready = false
      root.stale = false
    }
  }

  // The service can start after the shell, or restart; keep knocking.
  Timer {
    interval: 2000
    repeat: true
    running: !sock.connected && root.socketPath !== ""
    onTriggered: sock.connected = true
  }

  // Notices the beat stopping.
  Timer {
    interval: 1000
    repeat: true
    running: root.connected
    onTriggered: if (Date.now() - root.heardAt > root.staleAfterMs) root.stale = true
  }
}
