import QtQuick
import qs.Commons

// The top of a plugin's panel: a big glyph, the title, and the status in
// small capitals under it. Children go at the far end, such as halo's
// on/off switch.
//
// Shared by every plugin: bin/install copies it from common/qml/.
Item {
  id: hero

  property string icon: ""
  property color iconColor: foreground
  // How long the glyph takes to change color.
  property int fade: 400
  property string title: ""
  property string status: ""
  property color foreground: Color.foreground
  property string fontFamily: Style.font.family

  default property alias trailing: end.data

  implicitHeight: Math.max(glyph.implicitHeight, labels.implicitHeight, end.implicitHeight)

  Text {
    id: glyph
    anchors.left: parent.left
    anchors.verticalCenter: parent.verticalCenter
    textFormat: Text.PlainText
    text: hero.icon
    color: hero.iconColor
    font.family: hero.fontFamily
    font.pixelSize: Style.font.display
    Behavior on color {
      ColorAnimation { duration: Style.duration(hero.fade) }
    }
  }

  Column {
    id: labels
    anchors.left: glyph.right
    anchors.leftMargin: Style.space(14)
    anchors.right: end.left
    anchors.rightMargin: end.implicitWidth > 0 ? Style.space(12) : 0
    anchors.verticalCenter: parent.verticalCenter
    spacing: Style.space(2)

    Text {
      textFormat: Text.PlainText
      text: hero.title
      color: hero.foreground
      font.family: hero.fontFamily
      font.pixelSize: Style.font.subtitle
      font.bold: true
    }

    Text {
      width: parent.width
      textFormat: Text.PlainText
      text: hero.status.toUpperCase()
      color: Qt.darker(hero.foreground, 1.4)
      font.family: hero.fontFamily
      font.pixelSize: Style.font.caption
      font.bold: true
      font.letterSpacing: 1.2
      elide: Text.ElideRight
    }
  }

  Item {
    id: end
    anchors.right: parent.right
    anchors.verticalCenter: parent.verticalCenter
    implicitWidth: childrenRect.width
    implicitHeight: childrenRect.height
    width: implicitWidth
    height: implicitHeight
  }
}
