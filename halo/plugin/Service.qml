import QtQuick

// What the halo daemon last said, read through DaemonLink (copied from
// common/qml/ at install). It pushes its whole state on connect, every
// second and whenever anything changes, and the current color a few times
// a second while it fades; commands go back as plain lines on the same
// socket. See halo's src/protocol.rs.
Item {
  id: root

  // The connection, and whether what it last heard can be trusted.
  readonly property bool connected: link.connected
  readonly property bool fresh: link.fresh
  readonly property bool stale: link.stale
  // Shown in place of the panel's own status and problem while the
  // connection can't be trusted.
  readonly property string linkStatus: link.status
  readonly property string linkProblem: link.problem

  property bool power: false
  property string mode: "cycle"
  property string color: ""
  property real interval: 6
  property var paletteColors: []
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
    if (!_same(paletteColors, pal)) paletteColors = pal
    if (/^#[0-9a-f]{6}$/i.test(String(state.border))) border = state.border
    if (/^#[0-9a-f]{6}$/i.test(String(state.current))) current = state.current
    hardwareConnected = state.connected === true
    var devs = Array.isArray(state.devices) ? state.devices.map(String).slice(0, 16) : []
    if (!_same(devices, devs)) devices = devs
    problem = String(state.problem || "").slice(0, 400)
  }

  // Commands are fixed words and validated values, never text taken from
  // elsewhere, so nothing outside the protocol can reach the daemon.
  function send(command) { link.send(command) }

  function cycle() { send("cycle") }
  function togglePower() { send("toggle") }
  function choose(name) {
    if (/^[a-z]+$/.test(name)) send("color " + name)
  }
  function setInterval(seconds) {
    var s = Math.round(Number(seconds))
    if (isFinite(s) && s >= 1 && s <= 60) send("interval " + s)
  }

  DaemonLink {
    id: link
    name: "halo"
    receive: function(msg) {
      if (msg.type === "color") {
        if (/^#[0-9a-f]{6}$/i.test(String(msg.current))) root.current = msg.current
      } else if (msg.type === "state" || (msg.type === "reply" && msg.ok === true)) {
        root.apply(msg)
      }
    }
  }
}
