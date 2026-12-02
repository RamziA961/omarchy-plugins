import QtQuick
import Quickshell
import Quickshell.Io

// Holds one connection to the halo daemon. The daemon pushes its whole
// state on connect, every second and whenever anything changes, and the
// current color a few times a second while it fades; commands go back as
// plain lines on the same socket. See halo's src/protocol.rs.
Item {
  id: root

  readonly property string socketPath: {
    var runtime = Quickshell.env("XDG_RUNTIME_DIR")
    return runtime ? runtime + "/halo.sock" : ""
  }

  // The daemon sends every second; three missed beats mean it's stuck.
  readonly property int staleAfterMs: 3000

  // True once a state message has arrived on the open connection.
  property bool ready: false
  readonly property bool connected: sock.connected && ready
  // A state to trust: the daemon is up, has spoken lately, and what it
  // said was put together just now.
  readonly property bool fresh: connected && !stale
  property bool stale: false
  property real heardAt: 0

  property bool power: false
  property string mode: "cycle"
  property string color: ""
  property real interval: 6
  property var palette: []
  property color border: "#7aa2f7"
  property color current: "#000000"
  property bool hardwareConnected: false
  property var devices: []
  property string problem: ""

  // Rebuilding the tiles redraws them; only replace a list that changed.
  function _same(a, b) { return JSON.stringify(a) === JSON.stringify(b) }

  function apply(state) {
    power = state.power === true
    mode = String(state.mode || "cycle")
    color = String(state.color || "")
    if (typeof state.interval === "number" && isFinite(state.interval)) interval = state.interval
    var pal = Array.isArray(state.palette) ? state.palette.filter(function(p) {
      return p && typeof p.name === "string" && /^#[0-9a-f]{6}$/i.test(String(p.hex))
    }).slice(0, 16) : []
    if (!_same(palette, pal)) palette = pal
    if (/^#[0-9a-f]{6}$/i.test(String(state.border))) border = state.border
    if (/^#[0-9a-f]{6}$/i.test(String(state.current))) current = state.current
    hardwareConnected = state.connected === true
    var devs = Array.isArray(state.devices) ? state.devices.map(String).slice(0, 16) : []
    if (!_same(devices, devs)) devices = devs
    problem = String(state.problem || "").slice(0, 400)
    heardAt = Date.now()
    // A daemon stuck mid-frame still answers new clients with its last
    // state; its age gives that away. A clock set back reads as fresh.
    var age = Date.now() / 1000 - Number(state.read_at)
    stale = isFinite(age) && age * 1000 > staleAfterMs
    ready = true
  }

  function receive(line) {
    if (line.length > 65536) return
    var msg
    try { msg = JSON.parse(line) } catch (e) { return }
    if (!msg || typeof msg !== "object") return
    if (msg.type === "color") {
      if (/^#[0-9a-f]{6}$/i.test(String(msg.current))) current = msg.current
    } else if (msg.type === "state" || (msg.type === "reply" && msg.ok === true)) {
      apply(msg)
    }
  }

  // Commands are fixed words and validated values, never text taken from
  // elsewhere, so nothing outside the protocol can reach the daemon.
  function send(command) {
    if (!sock.connected) return
    sock.write(command + "\n")
    sock.flush()
  }

  function cycle() { send("cycle") }
  function togglePower() { send("toggle") }
  function choose(name) {
    if (/^[a-z]+$/.test(name)) send("color " + name)
  }
  function setInterval(seconds) {
    var s = Math.round(Number(seconds))
    if (isFinite(s) && s >= 1 && s <= 60) send("interval " + s)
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
