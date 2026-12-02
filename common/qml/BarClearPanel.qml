import QtQuick
import Quickshell
import qs.Ui

// A KeyboardPanel that leaves the bar out of its overlay.
//
// KeyboardPanel's overlay covers the bar and forwards clicks on it to the
// bar's buttons, but a plugin's bar only lists the plugin's own, so a click
// on another widget would just close this panel. With the bar strip left
// out, the click lands on the bar itself, that widget opens, and the bar
// closes this panel as it hands over.
//
// Shared by every plugin: bin/install copies it from common/qml/.
KeyboardPanel {
  id: panel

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
}
