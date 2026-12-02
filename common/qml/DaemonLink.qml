import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons as Commons

// One connection to a plugin's daemon, on $XDG_RUNTIME_DIR/<name>.sock.
// Every daemon behaves the same (see common/src/socket.rs): it sends its
// state as soon as anyone connects, again every second and on any change,
// stamped with read_at, and answers commands with a reply. This keeps the
// connection up, says whether what it hears can be trusted, and says so
// in words for the panel; what a state holds is the plugin's own
// Service.qml's business.
//
// Its strings are in link-i18n/, which bin/install copies beside it.
//
// Shared by every plugin: bin/install copies it from common/qml/.
Item {
  id: root

  // The plugin's name, which names its socket.
  property string name: ""

  readonly property string socketPath: {
    var runtime = Quickshell.env("XDG_RUNTIME_DIR")
    return runtime && name ? runtime + "/" + name + ".sock" : ""
  }

  // The daemon sends every second; three missed beats mean it's stuck.
  readonly property int staleAfterMs: 3000

  // True once a state has arrived on the open connection.
  property bool ready: false
  readonly property bool connected: sock.connected && ready
  // A state to trust: the daemon is up, has spoken lately, and what it
  // said was read just now.
  readonly property bool fresh: connected && !stale
  property bool stale: false
  property real heardAt: 0

  // In place of the panel's own status while it can't trust what it
  // heard, such as "Connecting"; empty when it can.
  readonly property string status: !connected ? strings.t("status.connecting")
    : stale ? strings.t("status.stopped")
    : ""
  // What's wrong with the service and what to do about it, for the
  // panel's problem line; empty when nothing is.
  readonly property string problem: !connected ? strings.t("problem.down").arg(name)
    : stale ? strings.t("problem.stale").arg(name)
    : ""

  Commons.Translations { id: strings; directory: Qt.resolvedUrl("link-i18n") }

  // Called with every message, parsed: states, replies, and the plugin's
  // own kinds. A function rather than a signal: a signal's `var` argument
  // is converted on the way, and its arrays stop being JavaScript arrays.
  property var receive: function(msg) {}

  // Sends one command line. Callers send only fixed words and checked
  // values, never text from elsewhere.
  function send(line) {
    if (!sock.connected) return
    sock.write(line + "\n")
    sock.flush()
  }

  function _receive(line) {
    if (line.length > 262144) return
    var msg
    try { msg = JSON.parse(line) } catch (e) { return }
    if (!msg || typeof msg !== "object") return
    // A successful reply carries the state too.
    if (msg.type === "state" || (msg.type === "reply" && msg.ok === true)) {
      heardAt = Date.now()
      // A daemon stuck mid-reading still answers new clients with its
      // last state; its age gives that away. A clock set back reads as
      // fresh.
      var age = Date.now() / 1000 - Number(msg.read_at)
      stale = isFinite(age) && age * 1000 > staleAfterMs
      ready = true
    }
    receive(msg)
  }

  Socket {
    id: sock
    path: root.socketPath
    connected: root.socketPath !== ""
    parser: SplitParser {
      onRead: function(line) { root._receive(line) }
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
