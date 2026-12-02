import QtQuick

// What the pulse daemon last said, read through DaemonLink (copied from
// common/qml/ at install). It sends its whole state as soon as anyone
// connects and again after every reading, once a second. Nothing is sent
// back. See pulse's src/protocol.rs.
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

  // Percentages are NaN when there's no reading yet.
  property real cpu: NaN
  property var cores: []
  property var cpuHistory: []
  // { one, five, fifteen }, or null.
  property var load: null
  // { total, used, available, cache, swapTotal, swapUsed, percent,
  // history }, or null.
  property var memory: null
  // [{ name, busy, vramUsed, vramTotal, power, clock, history }], the main
  // card first. Missing values are NaN.
  property var gpus: []
  // [{ name, count, cpu, memory }]
  property var topCpu: []
  property var topMemory: []
  property real busy: 70
  property real maxed: 90
  property color yellow: "#e0af68"
  property color red: "#f7768e"

  function _hex(v) { return /^#[0-9a-f]{6}$/i.test(String(v)) }
  function _num(v) { return typeof v === "number" && isFinite(v) }
  function _pct(v) { return _num(v) ? Math.max(0, Math.min(100, v)) : NaN }
  function _bytes(v) { return _num(v) && v >= 0 ? v : NaN }
  function _text(v) { return String(v === undefined || v === null ? "" : v).slice(0, 64) }

  // The lists are capped, so a broken daemon can't flood the panel.
  function _series(list, max) {
    if (!Array.isArray(list)) return []
    return list.slice(-max).map(function(v) { var p = _pct(v); return isNaN(p) ? 0 : p })
  }

  function _programs(list) {
    if (!Array.isArray(list)) return []
    return list.filter(function(p) { return p && typeof p === "object" }).slice(0, 10).map(function(p) {
      return {
        name: _text(p.name),
        count: _num(p.count) && p.count > 0 ? Math.round(p.count) : 1,
        cpu: _pct(p.cpu),
        memory: _bytes(p.memory)
      }
    })
  }

  function _memory(m) {
    if (!m || typeof m !== "object" || !_num(m.total) || m.total <= 0) return null
    return {
      total: m.total,
      used: _bytes(m.used),
      available: _bytes(m.available),
      cache: _bytes(m.cache),
      swapTotal: _bytes(m.swap_total),
      swapUsed: _bytes(m.swap_used),
      percent: _pct(m.percent),
      history: _series(m.history, 120)
    }
  }

  function _gpus(list) {
    if (!Array.isArray(list)) return []
    return list.filter(function(g) { return g && typeof g === "object" }).slice(0, 4).map(function(g) {
      return {
        name: _text(g.name),
        busy: _pct(g.busy),
        vramUsed: _bytes(g.vram_used),
        vramTotal: _bytes(g.vram_total),
        power: _num(g.power) && g.power >= 0 ? g.power : NaN,
        clock: _num(g.clock) && g.clock >= 0 ? g.clock : NaN,
        history: _series(g.history, 120)
      }
    })
  }

  function apply(state) {
    var c = state.cpu && typeof state.cpu === "object" ? state.cpu : {}
    cpu = _pct(c.percent)
    cores = _series(c.cores, 256)
    cpuHistory = _series(c.history, 120)
    var l = c.load
    load = l && _num(l.one) && _num(l.five) && _num(l.fifteen) ? { one: l.one, five: l.five, fifteen: l.fifteen } : null
    memory = _memory(state.memory)
    gpus = _gpus(state.gpus)
    topCpu = _programs(state.top_cpu)
    topMemory = _programs(state.top_memory)
    if (_num(state.busy) && _num(state.maxed) && state.busy < state.maxed) {
      busy = state.busy
      maxed = state.maxed
    }
    if (state.theme && _hex(state.theme.yellow)) yellow = state.theme.yellow
    if (state.theme && _hex(state.theme.red)) red = state.theme.red
  }

  DaemonLink {
    id: link
    name: "pulse"
    receive: function(msg) {
      if (msg.type === "state") root.apply(msg)
    }
  }
}
