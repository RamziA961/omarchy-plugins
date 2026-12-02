import QtQuick
import qs.Commons
import qs.Ui

// What goes inside a plugin's panel: the key catcher, a column that
// scrolls when it's taller than the panel, and the problem line under it.
// Children go into the column.
//
// Up and down scroll, unless `scrollKeys` is off; every other move, and
// those too when it is, arrives as `moved`. Escape and Tab are wired to
// the panel through `closeRequested` and `tabRequested`, as on any
// PanelKeyCatcher.
//
// Shared by every plugin: bin/install copies it from common/qml/.
PanelKeyCatcher {
  id: body

  default property alias content: column.data
  // Set the panel's contentHeight from this.
  readonly property real contentHeight: outer.implicitHeight
  property bool scrollKeys: true
  property real spacing: Style.space(12)

  // Why the panel can't show what it should; empty when it can.
  property string problem: ""
  property color problemColor: Color.urgent
  property string fontFamily: Style.font.family

  signal moved(int dx, int dy)

  onMoveRequested: function(dx, dy) {
    if (scrollKeys && dy !== 0) {
      flick.contentY = Math.max(0, Math.min(flick.contentHeight - flick.height, flick.contentY + dy * Style.space(40)))
      if (dx !== 0) body.moved(dx, 0)
    } else {
      body.moved(dx, dy)
    }
  }

  Flickable {
    id: flick
    anchors.fill: parent
    contentHeight: outer.implicitHeight
    boundsBehavior: Flickable.StopAtBounds
    clip: contentHeight > height
    interactive: contentHeight > height

    Column {
      id: outer
      x: Style.space(2)
      width: flick.width - Style.space(4)
      spacing: body.spacing

      Column {
        id: column
        width: parent.width
        spacing: body.spacing
      }

      Text {
        visible: body.problem !== ""
        width: parent.width
        textFormat: Text.PlainText
        text: body.problem
        color: body.problemColor
        wrapMode: Text.Wrap
        font.family: body.fontFamily
        font.pixelSize: Style.font.bodySmall
      }
    }
  }
}
