import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// The CPU temperature in the bar, in the bar's own color until the CPU
// warms up, then the theme's yellow, then its red. The panel puts a word to
// it and lists every temperature and fan speed airflow reads, by part.
Panel {
  id: root
  moduleName: "airflow"
  ipcTarget: "airflow"

  readonly property color foreground: bar ? bar.foreground : Commons.Color.foreground
  readonly property color dim: Qt.darker(foreground, 1.55)
  readonly property color urgent: bar ? bar.urgent : Commons.Color.urgent
  readonly property string fontFamily: bar ? bar.fontFamily : Style.font.family

  readonly property bool hasCpu: flow.fresh && !isNaN(flow.cpu)

  Commons.Translations { id: strings; directory: Qt.resolvedUrl("i18n") }

  Service { id: flow }

  function celsius(t) {
    return strings.t("value.celsius").arg(Commons.I18n.formatNumber(Math.round(t)))
  }

  // Below `warm` the number keeps `normal`, the color of the bar around it.
  function heat(t, normal) {
    if (isNaN(t)) return normal
    if (t >= flow.hot) return flow.red
    if (t >= flow.warm) return flow.yellow
    return normal
  }

  // "Cool · CPU 42 °C · GPU 26 °C"
  readonly property string statusText: {
    if (!flow.connected) return strings.t("status.waiting")
    if (flow.stale) return strings.t("status.stopped")
    var parts = []
    if (flow.feel !== "") parts.push(strings.t("feel." + flow.feel))
    if (!isNaN(flow.cpu)) parts.push(strings.t("status.cpu").arg(celsius(flow.cpu)))
    if (!isNaN(flow.gpu)) parts.push(strings.t("status.gpu").arg(celsius(flow.gpu)))
    return parts.length > 0 ? parts.join(" · ") : strings.t("status.none")
  }

  // Shown under the readings when they can't be trusted, or there are none.
  readonly property string problemText: !flow.connected ? strings.t("service.down")
    : flow.stale ? strings.t("service.stale")
    : flow.groups.length === 0 ? strings.t("service.empty")
    : ""

  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  onOpenedChanged: if (opened) Qt.callLater(function() { keyCatcher.forceActiveFocus() })

  // Just the number, "42°". Until there's a reading, a dash holds its
  // place; a stale one stays, dimmed, so the bar doesn't jump around.
  property real shownCpu: NaN
  Connections {
    target: flow
    function onCpuChanged() { if (!isNaN(flow.cpu)) root.shownCpu = flow.cpu }
  }
  readonly property string barLabel: isNaN(shownCpu) ? "–°" : Math.round(shownCpu) + "°"

  TextMetrics {
    id: labelMetrics
    font.family: root.fontFamily
    font.pixelSize: button.fontSize
    // Sized for the widest a reading gets, so the bar doesn't shift as
    // the temperature moves between one and two or three digits.
    text: "100°"
  }

  WidgetButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    text: root.barLabel
    horizontalMargin: 6
    // A fixed width, or the bar would shift as the number changes.
    fixedWidth: vertical ? -1 : Math.ceil(labelMetrics.advanceWidth) + Style.space(12)
    // Without fresh readings the number dims, as Omarchy's widgets do for
    // a thing that's off, rather than showing an old one in full color.
    foreground: root.hasCpu ? root.heat(flow.cpu, root.barForeground) : Qt.darker(root.barForeground, 1.55)
    tooltipText: root.opened ? "" : strings.t("bar.tooltip").arg(root.statusText)
    onPressed: function(b) { root.toggle() }
    Behavior on foreground {
      ColorAnimation { duration: Style.duration(400) }
    }
  }

  KeyboardPanel {
    id: panel
    anchorItem: button
    owner: root
    bar: root.bar
    open: root.opened
    focusTarget: keyCatcher
    contentWidth: panel.fittedContentWidth(Style.space(320))
    contentHeight: panel.fittedContentHeight(column.implicitHeight, Style.space(640))

    PanelKeyCatcher {
      id: keyCatcher
      anchors.fill: parent
      onCloseRequested: root.close()
      onTabRequested: function(direction) { root.switchPanel(direction) }
      // j/k and the arrows scroll when the list is taller than the panel.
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

          Repeater {
            model: flow.groups
            ReadingGroup {
              required property var modelData
              width: column.width
              group: modelData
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

  // Wind glyph, title, and a word for the warmth with the CPU and GPU.
  // Not fanlight's fan, so the two panels are easy to tell apart.
  component Hero: Item {
    implicitHeight: Math.max(heroIcon.implicitHeight, heroLabels.implicitHeight)

    Text {
      id: heroIcon
      anchors.left: parent.left
      anchors.verticalCenter: parent.verticalCenter
      textFormat: Text.PlainText
      text: "󰖝"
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

  // One part: a separator, its name, then a row per temperature or fan.
  // Old readings stay readable but faded, so it's clear they aren't live.
  component ReadingGroup: Column {
    property var group: ({})
    spacing: Style.space(6)
    opacity: flow.fresh ? 1 : 0.45

    PanelSeparator { foreground: root.foreground }

    PanelSectionHeader {
      text: strings.t("part." + group.part, group.part).toUpperCase()
      foreground: root.foreground
      fontFamily: root.fontFamily
    }

    Repeater {
      model: group.temps
      Reading {
        required property var modelData
        width: parent.width
        label: modelData.label
        value: root.celsius(modelData.celsius)
        // Only the CPU has thresholds; its sensors warm the same way.
        valueColor: group.part === "cpu" ? root.heat(modelData.celsius, root.dim) : root.dim
      }
    }

    Repeater {
      model: group.fans
      Reading {
        required property var modelData
        width: parent.width
        label: modelData.label
        // A graphics card stops its fan when it's cool; that's not a fault.
        value: modelData.rpm === 0 ? strings.t("value.idle")
          : strings.t("value.rpm").arg(Commons.I18n.formatNumber(modelData.rpm))
        valueColor: root.dim
      }
    }
  }

  // "Tctl          42 °C"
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
