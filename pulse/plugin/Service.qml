import QtQuick
import Quickshell
import Quickshell.Io

// Holds one connection to the pulse daemon, which sends its whole state as
// soon as anyone connects and again after every reading, once a second.
// Nothing is sent back. See pulse's src/protocol.rs.
Item {
  id: root

  readonly property string socketPath: {
    var runtime = Quickshell.env("XDG_RUNTIME_DIR")
    return runtime ? runtime + "/pulse.sock" : ""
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
