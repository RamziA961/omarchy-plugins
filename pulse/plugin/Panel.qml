import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// A graph of the CPU's load over the last 20 seconds in the bar, in the
// bar's own color until the CPU gets busy, then the theme's yellow, then its
// red. The panel shows the last two minutes of the CPU, each core, memory
// and the graphics cards, and the busiest programs.
Panel {
  id: root
  moduleName: "pulse"
  ipcTarget: "pulse"

  readonly property color foreground: bar ? bar.foreground : Commons.Color.foreground
  readonly property color dim: Qt.darker(foreground, 1.55)
  readonly property color urgent: bar ? bar.urgent : Commons.Color.urgent
  readonly property string fontFamily: bar ? bar.fontFamily : Style.font.family

  readonly property bool hasCpu: flow.fresh && !isNaN(flow.cpu)

  Commons.Translations { id: strings; directory: Qt.resolvedUrl("i18n") }

  Service { id: flow }

  function percent(p) {
    return strings.t("value.percent").arg(Commons.I18n.formatNumber(Math.round(p)))
  }

  // "10.9 GiB", "512 MiB".
  function size(bytes) {
    var gib = 1024 * 1024 * 1024
    if (bytes >= gib) return strings.t("value.gib").arg(Commons.I18n.formatNumber(bytes / gib, 1))
    return strings.t("value.mib").arg(Commons.I18n.formatNumber(Math.round(bytes / (1024 * 1024))))
  }

  // Below `busy` a figure keeps `normal`; then the theme's yellow, then red.
  function heat(p, normal) {
    if (isNaN(p)) return normal
    if (p >= flow.maxed) return flow.red
    if (p >= flow.busy) return flow.yellow
    return normal
  }

  // The main card always; another (integrated graphics, say) only once it
  // has done something in the last two minutes.
  readonly property var shownGpus: flow.gpus.filter(function(g, i) {
    return i === 0 || g.history.some(function(v) { return v > 0 })
  })

  // "CPU 19% · Memory 36% · GPU 6%"
  readonly property string statusText: {
    if (!flow.connected) return strings.t("status.waiting")
    if (flow.stale) return strings.t("status.stopped")
    var parts = []
    if (!isNaN(flow.cpu)) parts.push(strings.t("status.cpu").arg(percent(flow.cpu)))
    if (flow.memory && !isNaN(flow.memory.percent)) parts.push(strings.t("status.memory").arg(percent(flow.memory.percent)))
    if (flow.gpus.length > 0 && !isNaN(flow.gpus[0].busy)) parts.push(strings.t("status.gpu").arg(percent(flow.gpus[0].busy)))
    return parts.join(" · ")
  }

  // Shown at the bottom when the readings can't be trusted.
  readonly property string problemText: !flow.connected ? strings.t("service.down")
    : flow.stale ? strings.t("service.stale")
    : ""

  // The bar sizes its open-panel mark from this.
  readonly property real openPanelIndicatorWidth: barGraph.width

  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  onOpenedChanged: if (opened) Qt.callLater(function() { keyCatcher.forceActiveFocus() })

  // The graph's color: the bar's until the CPU is busy. Without fresh
  // readings it dims, as Omarchy's widgets do for a thing that's off.
  readonly property color barColor: hasCpu ? heat(flow.cpu, barForeground) : Qt.darker(barForeground, 1.55)

  WidgetButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    // A vertical bar is too narrow for a graph; it gets the number.
    text: vertical ? (root.hasCpu ? String(Math.round(flow.cpu)) : "–") : ""
    hasVisualContent: true
    horizontalMargin: 6
    // An icon's slot, so it sits among the icons.
    fixedWidth: vertical ? -1 : Style.bar.iconSlot
    foreground: root.barColor
    tooltipText: root.opened ? "" : strings.t("bar.tooltip").arg(root.statusText)
    onPressed: function(b) { root.toggle() }

    Graph {
      id: barGraph
      visible: !button.vertical
      anchors.centerIn: parent
      // As wide as the mark the bar draws under an open widget (55% of the
      // widget, at least 10), and that mark is told this width below, so
      // the two line up.
      width: Math.max(Style.space(10), Math.round(button.width * 0.55))
      height: Math.round(parent.height * 0.5)
      scale: button.pressScale
      // The last 20 seconds: enough to see a spike come and go.
      count: 20
      values: flow.cpuHistory
      color: root.barColor
      fillOpacity: 0.25
    }
  }

  KeyboardPanel {
    id: panel
    anchorItem: button
    owner: root
    bar: root.bar
    open: root.opened
    focusTarget: keyCatcher
    // KeyboardPanel's overlay covers the bar and forwards clicks on it to
    // the bar's buttons, but a plugin's bar only lists the plugin's own, so a
    // click on another widget would just close this panel. Leave the bar
    // strip out of the overlay instead: the click lands on the bar itself,
    // that widget opens, and the bar closes this panel as it hands over.
    mask: Region {
      width: panel.screenW
      height: panel.screenH
      Region {
        intersection: Intersection.Subtract
        x: panel.barPos === "right" ? panel.screenW - panel.barThickness : 0
        y: panel.barPos === "bottom" ? panel.screenH - panel.barThickness : 0
        width: panel.barPos === "left" || panel.barPos === "right" ? panel.barThickness : panel.screenW
        height: panel.barPos === "left" || panel.barPos === "right" ? panel.screenH : panel.barThickness
      }
    }
    // Wide enough for two columns of readings, and for sixteen cores'
    // bars to stay readable.
    contentWidth: panel.fittedContentWidth(Style.space(560))
    contentHeight: panel.fittedContentHeight(column.implicitHeight, Style.space(720))

    PanelKeyCatcher {
      id: keyCatcher
      anchors.fill: parent
      onCloseRequested: root.close()
      onTabRequested: function(direction) { root.switchPanel(direction) }
      // Up and down scroll when the panel is taller than the screen.
      onMoveRequested: function(dx, dy) {
        if (dy !== 0) flick.contentY = Math.max(0, Math.min(flick.contentHeight - flick.height, flick.contentY + dy * Style.space(40)))
      }

      Flickable {
        id: flick
        anchors.fill: parent
        contentHeight: column.implicitHeight
        boundsBehavior: Flickable.StopAtBounds
        clip: contentHeight > height
        interactive: contentHeight > height

        Column {
          id: column
          x: Style.space(2)
          width: flick.width - Style.space(4)
          spacing: Style.space(12)

          Hero { width: parent.width }

          CpuSection { width: column.width }

          // Memory beside the main graphics card, and any other card below.
          Grid {
            id: partGrid
            width: column.width
            columns: 2
            columnSpacing: Style.space(24)
            rowSpacing: Style.space(12)
            readonly property real cell: (width - columnSpacing) / 2

            MemorySection {
              width: partGrid.cell
              visible: flow.memory !== null
            }

            Repeater {
              model: root.shownGpus
              GpuSection {
                required property var modelData
                width: partGrid.cell
                gpu: modelData
              }
            }
          }

          // The busiest programs, by CPU beside by memory.
          Row {
            id: programColumns
            width: column.width
            spacing: Style.space(24)
            readonly property real cell: (width - spacing) / 2

            ProgramList {
              width: programColumns.cell
              title: strings.t("part.byCpu")
              programs: flow.topCpu
              byCpu: true
            }

            ProgramList {
              width: programColumns.cell
              title: strings.t("part.byMemory")
              programs: flow.topMemory
              byCpu: false
            }
          }

          Text {
            visible: root.problemText !== ""
            width: parent.width
            textFormat: Text.PlainText
            text: root.problemText
            color: root.urgent
            wrapMode: Text.Wrap
            font.family: root.fontFamily
            font.pixelSize: Style.font.bodySmall
          }
        }
      }
    }
  }

  // Pulse glyph, title, and the CPU, memory and GPU at a glance.
  component Hero: Item {
    implicitHeight: Math.max(heroIcon.implicitHeight, heroLabels.implicitHeight)

    Text {
      id: heroIcon
      anchors.left: parent.left
      anchors.verticalCenter: parent.verticalCenter
      textFormat: Text.PlainText
      // nf-md-pulse, U+F0430.
      text: "󰐰"
      color: root.hasCpu ? root.heat(flow.cpu, root.foreground) : root.dim
      font.family: root.fontFamily
      font.pixelSize: Style.font.display
      Behavior on color {
        ColorAnimation { duration: Style.duration(400) }
      }
    }

    Column {
      id: heroLabels
      anchors.left: heroIcon.right
      anchors.leftMargin: Style.space(14)
      anchors.right: parent.right
      anchors.verticalCenter: parent.verticalCenter
      spacing: Style.space(2)

      Text {
        textFormat: Text.PlainText
        text: strings.t("title")
        color: root.foreground
        font.family: root.fontFamily
        font.pixelSize: Style.font.subtitle
        font.bold: true
      }

      Text {
        width: parent.width
        textFormat: Text.PlainText
        text: root.statusText.toUpperCase()
        color: Qt.darker(root.foreground, 1.4)
        font.family: root.fontFamily
        font.pixelSize: Style.font.caption
        font.bold: true
        font.letterSpacing: 1.2
        elide: Text.ElideRight
      }
    }
  }

  // The whole CPU's last two minutes, each core now, and the load average.
  component CpuSection: Column {
    spacing: Style.space(8)
    opacity: flow.fresh ? 1 : 0.45

    PanelSeparator { foreground: root.foreground }

    SectionHead {
      width: parent.width
      title: strings.t("part.cpu")
      value: isNaN(flow.cpu) ? "" : root.percent(flow.cpu)
      valueColor: root.heat(flow.cpu, root.dim)
    }

    Graph {
      width: parent.width
      height: Style.space(64)
      values: flow.cpuHistory
      color: root.heat(flow.cpu, root.foreground)
      midline: true
      midlineColor: root.foreground
    }

    // One bar per core, filling from the bottom.
    Row {
      id: coreRow
      width: parent.width
      height: Style.space(26)
      spacing: Style.space(3)
      readonly property real bar: flow.cores.length > 0 ? (width - spacing * (flow.cores.length - 1)) / flow.cores.length : 0

      Repeater {
        model: flow.cores
        Item {
          required property var modelData
          width: coreRow.bar
          height: coreRow.height

          Rectangle {
            anchors.fill: parent
            radius: 2
            color: root.foreground
            opacity: 0.08
          }

          Rectangle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            radius: 2
            height: Math.max(1, parent.height * modelData / 100)
            color: root.heat(modelData, root.dim)
            Behavior on height {
              NumberAnimation { duration: Style.duration(300); easing.type: Easing.OutCubic }
            }
          }
        }
      }
    }

    Reading {
      width: parent.width
      visible: flow.load !== null
      label: strings.t("row.load")
      // Programs running or waiting to run, averaged over each span; one
      // per core (16 on a 16-thread CPU) means every core was kept busy.
      value: flow.load === null ? ""
        : [[1, flow.load.one], [5, flow.load.five], [15, flow.load.fifteen]].map(function(p) {
          return strings.t("value.loadOver").arg(Commons.I18n.formatNumber(p[0])).arg(Commons.I18n.formatNumber(p[1], 2))
        }).join(" · ")
    }
  }

  component MemorySection: Column {
    readonly property var m: flow.memory || ({ percent: NaN, history: [], used: NaN, cache: NaN, available: NaN, total: NaN, swapTotal: 0, swapUsed: 0 })
    spacing: Style.space(6)
    opacity: flow.fresh ? 1 : 0.45

    PanelSeparator { foreground: root.foreground }

    SectionHead {
      width: parent.width
      title: strings.t("part.memory")
      value: isNaN(m.percent) ? "" : root.percent(m.percent)
      valueColor: root.heat(m.percent, root.dim)
    }

    Graph {
      width: parent.width
      height: Style.space(40)
      values: m.history
      color: root.heat(m.percent, root.foreground)
    }

    Reading {
      width: parent.width
      label: strings.t("row.used")
      value: isNaN(m.used) ? "" : strings.t("value.of").arg(root.size(m.used)).arg(root.size(m.total))
    }
    Reading {
      width: parent.width
      label: strings.t("row.cache")
      value: isNaN(m.cache) ? "" : root.size(m.cache)
    }
    Reading {
      width: parent.width
      label: strings.t("row.available")
      value: isNaN(m.available) ? "" : root.size(m.available)
    }
    Reading {
      width: parent.width
      visible: m.swapTotal > 0
      label: strings.t("row.swap")
      value: strings.t("value.of").arg(root.size(m.swapUsed)).arg(root.size(m.swapTotal))
    }
  }

  component GpuSection: Column {
    property var gpu: ({})
    spacing: Style.space(6)
    opacity: flow.fresh ? 1 : 0.45

    PanelSeparator { foreground: root.foreground }

    SectionHead {
      width: parent.width
      title: strings.t("part.gpu")
      value: isNaN(gpu.busy) ? "" : root.percent(gpu.busy)
      valueColor: root.heat(gpu.busy, root.dim)
    }

    // The card's name comes from the system's PCI list, as plain text.
    Text {
      width: parent.width
      textFormat: Text.PlainText
      text: gpu.name
      color: root.dim
      font.family: root.fontFamily
      font.pixelSize: Style.font.bodySmall
      elide: Text.ElideRight
    }

    Graph {
      width: parent.width
      height: Style.space(40)
      values: gpu.history
      color: root.heat(gpu.busy, root.foreground)
    }

    Reading {
      width: parent.width
      visible: !isNaN(gpu.vramUsed) && !isNaN(gpu.vramTotal)
      label: strings.t("row.vram")
      value: strings.t("value.of").arg(root.size(gpu.vramUsed)).arg(root.size(gpu.vramTotal))
    }
    Reading {
      width: parent.width
      visible: !isNaN(gpu.power)
      label: strings.t("row.power")
      value: strings.t("value.watts").arg(Commons.I18n.formatNumber(Math.round(gpu.power)))
    }
    Reading {
      width: parent.width
      visible: !isNaN(gpu.clock)
      label: strings.t("row.clock")
      value: strings.t("value.mhz").arg(Commons.I18n.formatNumber(Math.round(gpu.clock)))
    }
  }

  // "brave (18)      1.4%" or "brave (18)    3.8 GiB".
  component ProgramList: Column {
    property string title: ""
    property var programs: []
    property bool byCpu: true
    spacing: Style.space(6)
    opacity: flow.fresh ? 1 : 0.45

    PanelSeparator { foreground: root.foreground }

    PanelSectionHeader {
      text: title.toUpperCase()
      foreground: root.foreground
      fontFamily: root.fontFamily
    }

    Repeater {
      model: programs
      Reading {
        required property var modelData
        width: parent.width
        label: modelData.count > 1 ? strings.t("value.count").arg(modelData.name).arg(modelData.count) : modelData.name
        value: byCpu
          ? strings.t("value.percent").arg(Commons.I18n.formatNumber(modelData.cpu, 1))
          : root.size(modelData.memory)
      }
    }

    Text {
      visible: programs.length === 0
      textFormat: Text.PlainText
      text: strings.t("programs.idle")
      color: root.dim
      font.family: root.fontFamily
      font.pixelSize: Style.font.body
    }
  }

  // A section's name, with its figure now on the right.
  component SectionHead: RowLayout {
    property string title: ""
    property string value: ""
    property color valueColor: root.dim
    spacing: Style.space(8)

    PanelSectionHeader {
      Layout.fillWidth: true
      text: parent.title.toUpperCase()
      foreground: root.foreground
      fontFamily: root.fontFamily
    }

    Text {
      textFormat: Text.PlainText
      text: parent.value
      color: parent.valueColor
      font.family: root.fontFamily
      font.pixelSize: Style.font.caption
      font.bold: true
      font.features: { "tnum": 1 }
    }
  }

  // "Used          10.9 GiB of 30.4 GiB"
  component Reading: RowLayout {
    property string label: ""
    property string value: ""
    property color valueColor: root.dim
    spacing: Style.space(8)

    Text {
      Layout.fillWidth: true
      textFormat: Text.PlainText
      text: parent.label
      color: root.foreground
      font.family: root.fontFamily
      font.pixelSize: Style.font.body
      elide: Text.ElideRight
    }

    Text {
      textFormat: Text.PlainText
      text: parent.value
      color: parent.valueColor
      font.family: root.fontFamily
      font.pixelSize: Style.font.body
      font.features: { "tnum": 1 }
    }
  }
}
