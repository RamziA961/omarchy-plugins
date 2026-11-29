import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// The CPU temperature in the bar, in the bar's own color until the CPU
// warms up, then the theme's yellow, then its red. The panel puts a word to
// it, lets you pick a fan profile when fan control is on in the config, and
// lists every temperature and fan speed airflow reads, by part.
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

  // The bar's tooltip: the status, then the fan profile when fan control is
  // on. "Fans: Balanced", "Fans: Balanced (dry run)", or "Fans: not
  // driven" when the controller reports a problem.
  readonly property string barTooltip: {
    if (!showControl || flow.stale) return statusText
    var fans = flow.controlProblem !== "" ? strings.t("tooltip.notDriven")
      : flow.controlMode === "dry-run" ? strings.t("tooltip.dryRun").arg(profileLabel(flow.profile))
      : profileLabel(flow.profile)
    return statusText + " · " + strings.t("tooltip.fans").arg(fans)
  }

  // Shown under the readings when they can't be trusted, or there are none.
  readonly property string problemText: !flow.connected ? strings.t("service.down")
    : flow.stale ? strings.t("service.stale")
    : flow.groups.length === 0 ? strings.t("service.empty")
    : ""

  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  // Fan control shows only once it's turned on in the config.
  readonly property bool showControl: flow.connected && flow.controlMode !== "off"
  // The profile the keyboard is on; -1 until an arrow is pressed.
  property int profileCursor: -1

  onOpenedChanged: if (opened) {
    profileCursor = -1
    Qt.callLater(function() { keyCatcher.forceActiveFocus() })
  }

  function profileLabel(name) {
    return strings.t("profile." + name, name)
  }

  // Left and right walk the profiles, starting from the one in use.
  function moveProfile(dx) {
    var n = flow.profiles.length
    var at = profileCursor >= 0 ? profileCursor : flow.profiles.indexOf(flow.profile)
    profileCursor = Math.max(0, Math.min(n - 1, (profileCursor >= 0 ? at + dx : at)))
  }

  // Every fan airflow reads, from the Fans group.
  readonly property var fans: {
    var g = flow.groups.filter(function(g) { return g.part === "fans" })
    return g.length > 0 ? g[0].fans : []
  }

  function coolsAPart(f) { return /^(CPU|Pump|GPU)/.test(f.label) }
  readonly property var partFans: fans.filter(coolsAPart)
  readonly property var caseFans: fans.filter(function(f) { return !coolsAPart(f) })

  // The control entry for a fan in the Fans group, or null.
  function controlOf(label) {
    var fans = flow.controlFans
    for (var i = 0; i < fans.length; i++) if (fans[i].label === label) return fans[i]
    return null
  }

  // What airflow set a fan to: "30%", or "100% · too hot".
  function fanValue(f) {
    var pct = strings.t("value.percent").arg(Commons.I18n.formatNumber(Math.round(f.percent)))
    return f.why === "too-hot" || f.why === "no-cpu" ? pct + " · " + strings.t("why." + f.why) : pct
  }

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
    tooltipText: root.opened ? "" : strings.t("bar.tooltip").arg(root.barTooltip)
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
    // Wide enough for the readings in two columns and the five profiles
    // on one line, so the panel doesn't need to scroll.
    contentWidth: panel.fittedContentWidth(Style.space(560))
    contentHeight: panel.fittedContentHeight(column.implicitHeight, Style.space(640))

    PanelKeyCatcher {
      id: keyCatcher
      anchors.fill: parent
      onCloseRequested: root.close()
      onTabRequested: function(direction) { root.switchPanel(direction) }
      // Up and down scroll when the list is taller than the panel; left
      // and right walk the profiles, and Enter picks one.
      onMoveRequested: function(dx, dy) {
        if (dy !== 0) flick.contentY = Math.max(0, Math.min(flick.contentHeight - flick.height, flick.contentY + dy * Style.space(40)))
        if (dx !== 0 && root.showControl) root.moveProfile(dx)
      }
      onActivateRequested: if (root.showControl && root.profileCursor >= 0) flow.setProfile(flow.profiles[root.profileCursor])
      // 1-5 pick a profile directly.
      onTextKey: function(t) {
        var i = parseInt(t, 10) - 1
        if (root.showControl && i >= 0 && i < flow.profiles.length) flow.setProfile(flow.profiles[i])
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

          FanSection {
            width: column.width
            visible: root.fans.length > 0 || root.showControl
          }

          // The temperatures in two columns: CPU beside GPU, and so on down.
          // The fans have their own section above, under the profiles.
          Grid {
            id: groupGrid
            width: column.width
            columns: 2
            columnSpacing: Style.space(24)
            rowSpacing: Style.space(12)
            readonly property real cell: (width - columnSpacing) / 2

            Repeater {
              model: flow.groups.filter(function(g) { return g.part !== "fans" })
              ReadingGroup {
                required property var modelData
                width: groupGrid.cell
                group: modelData
              }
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
  // Not halo's fan, so the two panels are easy to tell apart.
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

  // Every fan, under the profiles that drive them, so picking one shows its
  // effect right below. The profiles show only when fan control is on in
  // the config. A dry run says it only shows; a problem says why airflow
  // isn't driving the fans.
  component FanSection: Column {
    spacing: Style.space(8)
    opacity: flow.fresh ? 1 : 0.45

    PanelSeparator { foreground: root.foreground }

    PanelSectionHeader {
      text: strings.t("part.fans").toUpperCase()
      foreground: root.foreground
      fontFamily: root.fontFamily
    }

    ButtonGroup {
      id: profileButtons
      visible: root.showControl
      width: parent.width
      options: flow.profiles.map(function(p) { return { value: p, label: root.profileLabel(p) } })
      value: flow.profile
      focusable: false
      cursorIndex: root.profileCursor
      foreground: root.foreground
      fontFamily: root.fontFamily
      fontSize: Style.font.bodySmall
      onChanged: function(v) { flow.setProfile(v) }
      onHovered: function(i, on) { if (on) root.profileCursor = i }
    }

    // Fans that cool a part (CPU, pump, GPU) on the left, case fans on the
    // right, so the case fans stay together however many there are.
    Row {
      id: fanColumns
      width: parent.width
      spacing: Style.space(24)
      readonly property real cell: (width - spacing) / 2

      Repeater {
        model: [root.partFans, root.caseFans]
        Column {
          id: fanColumn
          required property var modelData
          width: fanColumns.cell
          spacing: Style.space(6)

          Repeater {
            model: fanColumn.modelData
            FanReading {
              required property var modelData
              width: fanColumns.cell
              fan: modelData
            }
          }
        }
      }
    }

    Text {
      visible: root.showControl && (flow.controlMode === "dry-run" || flow.controlProblem !== "")
      width: parent.width
      textFormat: Text.PlainText
      text: flow.controlProblem !== "" ? flow.controlProblem : strings.t("control.dryRun")
      color: flow.controlProblem !== "" ? root.urgent : root.dim
      wrapMode: Text.Wrap
      font.family: root.fontFamily
      font.pixelSize: Style.font.bodySmall
    }
  }

  // One part: a separator, its name, then a row per temperature.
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

  }

  // "System fan 2    756 RPM · 30%": what it's doing, then, for a fan
  // airflow drives, what airflow set.
  component FanReading: Reading {
    property var fan: ({})
    readonly property var driven: root.showControl ? root.controlOf(fan.label) : null
    readonly property bool alarm: driven !== null && (driven.why === "too-hot" || driven.why === "no-cpu")
    // A graphics card stops its fan when it's cool; that's not a fault.
    readonly property string speed: fan.rpm === 0 ? strings.t("value.idle")
      : strings.t("value.rpm").arg(Commons.I18n.formatNumber(fan.rpm))
    label: fan.label
    value: driven !== null && !isNaN(driven.percent) ? speed + " · " + root.fanValue(driven) : speed
    valueColor: alarm ? root.urgent : root.dim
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
