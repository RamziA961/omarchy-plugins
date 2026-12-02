import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// A fan icon in the bar, tinted with the color the fans show now. Its panel
// turns the lights on and off, picks Cycle or one theme color, and sets how
// long each color takes to fade into the next.
Panel {
  id: root
  moduleName: "halo"
  ipcTarget: "halo"

  readonly property color foreground: bar ? bar.foreground : Commons.Color.foreground
  readonly property color dim: Qt.darker(foreground, 1.55)
  readonly property color urgent: bar ? bar.urgent : Commons.Color.urgent
  readonly property string fontFamily: bar ? bar.fontFamily : Style.font.family

  // The tiles are asked for as rounded rectangles, so they keep a radius
  // even where Hyprland draws square windows.
  readonly property real tileRadius: Math.max(Style.space(6), Style.cornerRadius)
  readonly property int columns: 4
  readonly property real ringWidth: Style.space(2)
  readonly property real ringGap: Style.space(2)

  // Cursor stops: -1 is the power switch, 0 the Cycle tile, 1..n the
  // colors, and tiles.length the fade slider.
  readonly property var tiles: [{ id: "cycle", hex: "" }].concat(fan.palette.map(function(p) {
    return { id: String(p.name), hex: String(p.hex) }
  }))
  readonly property int sliderStop: tiles.length
  property int cursor: -1
  property bool cursorActive: false

  readonly property string statusText: !fan.connected ? strings.t("status.connecting")
    : fan.stale ? strings.t("status.stopped")
    : !fan.power ? strings.t("status.off")
    : fan.mode === "cycle" ? strings.t("status.cycling")
    : strings.t("status.holding").arg(colorName(fan.color))

  // Shown in place of the status when the lights can't be driven.
  readonly property string problemText: !fan.connected ? strings.t("service.down")
    : fan.stale ? strings.t("service.stale")
    : fan.problem

  Commons.Translations { id: strings; directory: Qt.resolvedUrl("i18n") }

  Service { id: fan }

  function colorName(id) {
    return id === "" ? "" : strings.t("color." + id, id)
  }

  function selected(id) {
    if (id === "cycle") return fan.mode === "cycle"
    return fan.mode === "fixed" && fan.color === id
  }

  function choose(id) {
    if (id === "cycle") fan.cycle()
    else fan.choose(id)
  }

  function activateCursor() {
    if (cursor === -1) fan.togglePower()
    else if (cursor >= 0 && cursor < tiles.length) choose(tiles[cursor].id)
  }

  function nudgeInterval(delta) {
    fan.setInterval(Math.max(1, Math.min(60, fan.interval + delta)))
  }

  // Arrows walk the switch, the tile grid and the slider as one layout:
  // down from the switch into the grid, down from the last row onto the
  // slider, where left and right change the fade time.
  function moveCursor(dx, dy) {
    var n = tiles.length
    if (cursor === -1) {
      if (dy > 0) cursor = 0
      return
    }
    if (cursor === sliderStop) {
      if (dx !== 0) nudgeInterval(dx)
      else if (dy < 0) cursor = Math.floor((n - 1) / columns) * columns
      return
    }
    if (dx !== 0) {
      cursor = Math.max(0, Math.min(n - 1, cursor + dx))
    } else if (dy < 0) {
      cursor = cursor < columns ? -1 : cursor - columns
    } else if (dy > 0) {
      var below = cursor + columns
      cursor = below < n ? below : (Math.floor(cursor / columns) === Math.floor((n - 1) / columns) ? sliderStop : n - 1)
    }
  }

  function hoverCursor(stop) {
    cursorActive = true
    cursor = stop
  }

  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  onOpenedChanged: if (opened) {
    cursor = -1
    cursorActive = false
    Qt.callLater(function() { keyCatcher.forceActiveFocus() })
  }

  // The slider sends at most one command per beat while it's dragged, and
  // always the value it ends on.
  property real pendingInterval: -1
  Timer {
    id: intervalThrottle
    interval: 120
    onTriggered: if (root.pendingInterval > 0) {
      fan.setInterval(root.pendingInterval)
      root.pendingInterval = -1
    }
  }
  function dragInterval(v) {
    pendingInterval = v
    if (!intervalThrottle.running) intervalThrottle.start()
  }

  BarIconButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    text: "󰈐"
    // The icon shows what the fans show; off reads at a glance as dimmed,
    // the way Omarchy's other bar icons show a thing turned off.
    foreground: fan.fresh && fan.power ? fan.current : Qt.darker(root.barForeground, 1.55)
    tooltipText: root.opened ? "" : strings.t("bar.tooltip").arg(root.statusText)
    onPressed: function(b) {
      if (b === Qt.RightButton) fan.togglePower()
      else root.toggle()
    }
    Behavior on foreground {
      ColorAnimation { duration: Style.duration(200) }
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
    contentWidth: panel.fittedContentWidth(Style.space(340))
    contentHeight: panel.fittedContentHeight(column.implicitHeight, Style.space(520))

    PanelKeyCatcher {
      id: keyCatcher
      anchors.fill: parent
      onMoveRequested: function(dx, dy) {
        if (!root.cursorActive) { root.cursorActive = true; return }
        root.moveCursor(dx, dy)
      }
      onActivateRequested: if (root.cursorActive) root.activateCursor()
      onCloseRequested: root.close()
      onTabRequested: function(direction) { root.switchPanel(direction) }
      onTextKey: function(t) {
        var key = t.toLowerCase()
        var digit = parseInt(key, 10)
        if (key === "c") fan.cycle()
        else if (key === "o") fan.togglePower()
        else if (key === "+" || key === "=") root.nudgeInterval(1)
        else if (key === "-") root.nudgeInterval(-1)
        else if (digit >= 1 && digit < root.tiles.length) root.choose(root.tiles[digit].id)
      }

      Column {
        id: column
        x: Style.space(2)
        width: parent.width - Style.space(4)
        spacing: Style.space(12)

        Hero { width: parent.width }

        PanelSeparator { foreground: root.foreground }

        Grid {
          id: grid
          width: parent.width
          columns: root.columns
          columnSpacing: Style.space(8)
          rowSpacing: Style.space(10)
          readonly property real cell: (width - columnSpacing * (columns - 1)) / columns
          opacity: fan.fresh ? 1 : 0.4
          enabled: fan.fresh

          Repeater {
            model: root.tiles
            Tile {
              required property var modelData
              required property int index
              width: grid.cell
              tileId: modelData.id
              hex: modelData.hex
              stop: index
            }
          }
        }

        PanelSeparator { foreground: root.foreground }

        FadeRow { width: parent.width }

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

  // Fan glyph, title and status, with the on/off switch at the end.
  component Hero: Item {
    implicitHeight: Math.max(heroIcon.implicitHeight, heroLabels.implicitHeight, powerSwitch.implicitHeight)

    Text {
      id: heroIcon
      anchors.left: parent.left
      anchors.verticalCenter: parent.verticalCenter
      textFormat: Text.PlainText
      text: "󰈐"
      color: fan.fresh && fan.power ? fan.current : root.dim
      font.family: root.fontFamily
      font.pixelSize: Style.font.display
      Behavior on color {
        ColorAnimation { duration: Style.duration(200) }
      }
    }

    Column {
      id: heroLabels
      anchors.left: heroIcon.right
      anchors.leftMargin: Style.space(14)
      anchors.right: powerSwitch.left
      anchors.rightMargin: Style.space(12)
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

    ToggleSwitch {
      id: powerSwitch
      anchors.right: parent.right
      anchors.verticalCenter: parent.verticalCenter
      checked: fan.power
      interactive: fan.fresh
      hasCursor: root.cursorActive && root.cursor === -1
      foreground: root.foreground
      onHovered: function(on) { if (on) root.hoverCursor(-1) }
      onToggled: fan.togglePower()

      PanelToolTip {
        visible: powerSwitch.containsMouse
        text: fan.power ? strings.t("power.on") : strings.t("power.off")
        fontFamily: root.fontFamily
      }
    }
  }

  // One rounded swatch with its name under it. The selected one is ringed
  // in the window border color; the keyboard cursor rings it faintly.
  component Tile: Item {
    id: tile
    property string tileId: ""
    property string hex: ""
    property int stop: 0
    readonly property bool isCycle: tileId === "cycle"
    readonly property bool chosen: root.selected(tileId)
    readonly property bool hasCursor: root.cursorActive && root.cursor === stop
    readonly property real swatchHeight: Math.round(width * 0.62)

    implicitHeight: swatchHeight + Style.space(4) + label.implicitHeight

    Item {
      id: swatch
      width: parent.width
      height: tile.swatchHeight

      Rectangle {
        anchors.fill: parent
        radius: root.tileRadius + root.ringGap
        color: "transparent"
        border.width: root.ringWidth
        // Off keeps the remembered choice visible, faded, so turning the
        // lights back on shows where it will resume.
        border.color: tile.chosen ? Qt.alpha(fan.border, fan.power ? 1 : 0.4)
          : tile.hasCursor || mouse.containsMouse ? Qt.alpha(root.foreground, 0.35)
          : "transparent"
      }

      Rectangle {
        anchors.fill: parent
        anchors.margins: root.ringWidth + root.ringGap
        radius: root.tileRadius
        color: tile.isCycle ? "transparent" : tile.hex
        visible: !tile.isCycle
      }

      // Cycle shows every color it moves through.
      Rectangle {
        anchors.fill: parent
        anchors.margins: root.ringWidth + root.ringGap
        radius: root.tileRadius
        visible: tile.isCycle
        gradient: Gradient {
          orientation: Gradient.Horizontal
          GradientStop { position: 0 / 6; color: root.paletteHex(0) }
          GradientStop { position: 1 / 6; color: root.paletteHex(1) }
          GradientStop { position: 2 / 6; color: root.paletteHex(2) }
          GradientStop { position: 3 / 6; color: root.paletteHex(3) }
          GradientStop { position: 4 / 6; color: root.paletteHex(4) }
          GradientStop { position: 5 / 6; color: root.paletteHex(5) }
          GradientStop { position: 6 / 6; color: root.paletteHex(6) }
        }
      }
    }

    Text {
      id: label
      anchors.top: swatch.bottom
      anchors.topMargin: Style.space(4)
      width: parent.width
      horizontalAlignment: Text.AlignHCenter
      textFormat: Text.PlainText
      text: tile.isCycle ? strings.t("tile.cycle") : root.colorName(tile.tileId)
      color: tile.chosen && fan.power ? root.foreground : root.dim
      font.family: root.fontFamily
      font.pixelSize: Style.font.caption
      font.bold: tile.chosen
      elide: Text.ElideRight
    }

    MouseArea {
      id: mouse
      anchors.fill: parent
      hoverEnabled: true
      cursorShape: Qt.PointingHandCursor
      onEntered: root.hoverCursor(tile.stop)
      onClicked: root.choose(tile.tileId)
    }
  }

  function paletteHex(i) {
    var p = fan.palette
    return p.length > 0 ? p[Math.min(i, p.length - 1)].hex : root.dim
  }

  // "Fade time   6 seconds per color" over the slider.
  component FadeRow: CursorSurface {
    id: fadeRow
    hasCursor: root.cursorActive && root.cursor === root.sliderStop
    foreground: root.foreground
    implicitHeight: fadeColumn.implicitHeight + Style.spacing.rowPaddingX
    opacity: fan.fresh ? (fan.mode === "cycle" && fan.power ? 1 : 0.55) : 0.4
    enabled: fan.fresh

    MouseArea {
      anchors.fill: parent
      hoverEnabled: true
      acceptedButtons: Qt.NoButton
      onEntered: root.hoverCursor(root.sliderStop)
    }

    Column {
      id: fadeColumn
      anchors.left: parent.left
      anchors.right: parent.right
      anchors.verticalCenter: parent.verticalCenter
      anchors.leftMargin: Style.space(10)
      anchors.rightMargin: Style.space(10)
      spacing: Style.space(8)

      RowLayout {
        width: parent.width
        spacing: Style.space(8)

        Text {
          textFormat: Text.PlainText
          text: strings.t("fade.label")
          color: root.foreground
          font.family: root.fontFamily
          font.pixelSize: Style.font.body
        }

        Text {
          Layout.fillWidth: true
          horizontalAlignment: Text.AlignRight
          textFormat: Text.PlainText
          readonly property int seconds: Math.round(slider.dragging ? slider.liveValue : fan.interval)
          text: strings.tn("fade.value", seconds).arg(Commons.I18n.formatNumber(seconds))
          color: root.dim
          font.family: root.fontFamily
          font.pixelSize: Style.font.body
          elide: Text.ElideRight
        }
      }

      PanelSlider {
        id: slider
        bar: root.bar
        width: parent.width
        minimum: 1
        maximum: 60
        step: 1
        integer: true
        value: fan.interval
        onMoved: function(v) { root.dragInterval(v) }
        onReleased: function(v) { fan.setInterval(v) }
      }
    }
  }
}
