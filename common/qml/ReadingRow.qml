import QtQuick
import QtQuick.Layouts
import qs.Commons

// One reading in a panel: its name on the left, its value on the right in
// figures that line up. "Used          10.9 GiB of 30.4 GiB"
//
// Shared by every plugin: bin/install copies it from common/qml/.
RowLayout {
  id: row

  property string label: ""
  property string value: ""
  property color foreground: Color.foreground
  property color valueColor: Qt.darker(foreground, 1.55)
  property string fontFamily: Style.font.family

  spacing: Style.space(8)

  Text {
    Layout.fillWidth: true
    textFormat: Text.PlainText
    text: row.label
    color: row.foreground
    font.family: row.fontFamily
    font.pixelSize: Style.font.body
    elide: Text.ElideRight
  }

  Text {
    textFormat: Text.PlainText
    text: row.value
    color: row.valueColor
    font.family: row.fontFamily
    font.pixelSize: Style.font.body
    font.features: { "tnum": 1 }
  }
}
