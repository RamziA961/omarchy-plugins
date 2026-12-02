import QtQuick

// What the airflow daemon last said, read through DaemonLink (copied from
// common/qml/ at install). It sends its whole state as soon as anyone
// connects and again after every reading, once a second. The command
// `profile <name>` goes back on the same socket. See airflow's
// src/protocol.rs.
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

  // What airflow does with the fans; see src/controller.rs. "off" hides
  // fan control from the panel.
  readonly property var profiles: ["bios", "quiet", "balanced", "performance", "full"]
  property string controlMode: "off"
  property string profile: "bios"
  // [{ label, percent (NaN when the BIOS has it), why }]
  property var controlFans: []
  property string controlProblem: ""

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

  function _control(c) {
    var modes = ["off", "dry-run", "on"]
    var whys = ["curve", "no-cpu", "too-hot", "full"]
    if (!c || typeof c !== "object" || modes.indexOf(c.mode) < 0) {
      controlMode = "off"
      return
    }
    controlMode = c.mode
    profile = profiles.indexOf(c.profile) >= 0 ? c.profile : "bios"
    controlFans = (Array.isArray(c.fans) ? c.fans : []).filter(function(f) { return f }).slice(0, 8).map(function(f) {
      var p = typeof f.percent === "number" && isFinite(f.percent) ? Math.max(0, Math.min(100, f.percent)) : NaN
      return { label: _text(f.label), percent: p, why: whys.indexOf(f.why) >= 0 ? f.why : "" }
    })
    controlProblem = String(c.problem || "").slice(0, 300)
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
    _control(state.control)
  }

  // Only a profile from the fixed list is ever sent, so nothing else can
  // reach the daemon from here.
  function setProfile(name) {
    if (profiles.indexOf(name) >= 0) link.send("profile " + name)
  }

  DaemonLink {
    id: link
    name: "airflow"
    receive: function(msg) {
      if (msg.type === "state" || (msg.type === "reply" && msg.ok === true)) root.apply(msg)
    }
  }
}
