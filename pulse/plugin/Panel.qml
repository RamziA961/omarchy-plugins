pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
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
    if (flow.linkStatus !== "") return flow.linkStatus
    var parts = []
    if (!isNaN(flow.cpu)) parts.push(strings.t("status.cpu").arg(percent(flow.cpu)))
    if (flow.memory && !isNaN(flow.memory.percent)) parts.push(strings.t("status.memory").arg(percent(flow.memory.percent)))
    if (flow.gpus.length > 0 && !isNaN(flow.gpus[0].busy)) parts.push(strings.t("status.gpu").arg(percent(flow.gpus[0].busy)))
    return parts.join(" · ")
  }

  // Shown at the bottom when the readings can't be trusted.
  readonly property string problemText: flow.linkProblem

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

  BarClearPanel {
    id: panel
    anchorItem: button
    owner: root
    bar: root.bar
    open: root.opened
    focusTarget: keyCatcher
    // Wide enough for two columns of readings, and for sixteen cores'
    // bars to stay readable.
    contentWidth: panel.fittedContentWidth(Style.space(560))
    contentHeight: panel.fittedContentHeight(keyCatcher.contentHeight, Style.space(720))

    PanelBody {
      id: keyCatcher
      anchors.fill: parent
      problem: root.problemText
      problemColor: root.urgent
      fontFamily: root.fontFamily
      onCloseRequested: root.close()
      onTabRequested: function(direction) { root.switchPanel(direction) }

      Hero { width: parent.width }

      CpuSection { width: parent.width }

      // Memory beside the main graphics card, and any other card below.
      Grid {
        id: partGrid
        width: parent.width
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
        width: parent.width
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
    }
  }

  // Pulse glyph, title, and the CPU, memory and GPU at a glance.
  component Hero: HeroHeader {
    // nf-md-pulse, U+F0430.
    icon: "󰐰"
    iconColor: root.hasCpu ? root.heat(flow.cpu, root.foreground) : root.dim
    title: strings.t("title")
    status: root.statusText
    foreground: root.foreground
    fontFamily: root.fontFamily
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
          id: core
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
            height: Math.max(1, parent.height * core.modelData / 100)
            color: root.heat(core.modelData, root.dim)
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
    id: memorySection
    readonly property var m: flow.memory || ({ percent: NaN, history: [], used: NaN, cache: NaN, available: NaN, total: NaN, swapTotal: 0, swapUsed: 0 })
    spacing: Style.space(6)
    opacity: flow.fresh ? 1 : 0.45

    PanelSeparator { foreground: root.foreground }

    SectionHead {
      width: parent.width
      title: strings.t("part.memory")
      value: isNaN(memorySection.m.percent) ? "" : root.percent(memorySection.m.percent)
      valueColor: root.heat(memorySection.m.percent, root.dim)
    }

    Graph {
      width: parent.width
      height: Style.space(40)
      values: memorySection.m.history
      color: root.heat(memorySection.m.percent, root.foreground)
    }

    Reading {
      width: parent.width
      label: strings.t("row.used")
      value: isNaN(memorySection.m.used) ? "" : strings.t("value.of").arg(root.size(memorySection.m.used)).arg(root.size(memorySection.m.total))
    }
    Reading {
      width: parent.width
      label: strings.t("row.cache")
      value: isNaN(memorySection.m.cache) ? "" : root.size(memorySection.m.cache)
    }
    Reading {
      width: parent.width
      label: strings.t("row.available")
      value: isNaN(memorySection.m.available) ? "" : root.size(memorySection.m.available)
    }
    Reading {
      width: parent.width
      visible: memorySection.m.swapTotal > 0
      label: strings.t("row.swap")
      value: strings.t("value.of").arg(root.size(memorySection.m.swapUsed)).arg(root.size(memorySection.m.swapTotal))
    }
  }

  component GpuSection: Column {
    id: gpuSection
    property var gpu: ({})
    spacing: Style.space(6)
    opacity: flow.fresh ? 1 : 0.45

    PanelSeparator { foreground: root.foreground }

    SectionHead {
      width: parent.width
      title: strings.t("part.gpu")
      value: isNaN(gpuSection.gpu.busy) ? "" : root.percent(gpuSection.gpu.busy)
      valueColor: root.heat(gpuSection.gpu.busy, root.dim)
    }

    // The card's name comes from the system's PCI list, as plain text.
    Text {
      width: parent.width
      textFormat: Text.PlainText
      text: gpuSection.gpu.name
      color: root.dim
      font.family: root.fontFamily
      font.pixelSize: Style.font.bodySmall
      elide: Text.ElideRight
    }

    Graph {
      width: parent.width
      height: Style.space(40)
      values: gpuSection.gpu.history
      color: root.heat(gpuSection.gpu.busy, root.foreground)
    }

    Reading {
      width: parent.width
      visible: !isNaN(gpuSection.gpu.vramUsed) && !isNaN(gpuSection.gpu.vramTotal)
      label: strings.t("row.vram")
      value: strings.t("value.of").arg(root.size(gpuSection.gpu.vramUsed)).arg(root.size(gpuSection.gpu.vramTotal))
    }
    Reading {
      width: parent.width
      visible: !isNaN(gpuSection.gpu.power)
      label: strings.t("row.power")
      value: strings.t("value.watts").arg(Commons.I18n.formatNumber(Math.round(gpuSection.gpu.power)))
    }
    Reading {
      width: parent.width
      visible: !isNaN(gpuSection.gpu.clock)
      label: strings.t("row.clock")
      value: strings.t("value.mhz").arg(Commons.I18n.formatNumber(Math.round(gpuSection.gpu.clock)))
    }
  }

  // "brave (18)      1.4%" or "brave (18)    3.8 GiB".
  component ProgramList: Column {
    id: programList
    property string title: ""
    property var programs: []
    property bool byCpu: true
    spacing: Style.space(6)
    opacity: flow.fresh ? 1 : 0.45

    PanelSeparator { foreground: root.foreground }

    PanelSectionHeader {
      text: programList.title.toUpperCase()
      foreground: root.foreground
      fontFamily: root.fontFamily
    }

    Repeater {
      model: programList.programs
      Reading {
        required property var modelData
        width: programList.width
        label: modelData.count > 1 ? strings.t("value.count").arg(modelData.name).arg(modelData.count) : modelData.name
        value: programList.byCpu
          ? strings.t("value.percent").arg(Commons.I18n.formatNumber(modelData.cpu, 1))
          : root.size(modelData.memory)
      }
    }

    Text {
      visible: programList.programs.length === 0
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
  component Reading: ReadingRow {
    foreground: root.foreground
    valueColor: root.dim
    fontFamily: root.fontFamily
  }
}
