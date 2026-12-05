import QtQuick

// A graph of percentages, 0 at the bottom and 100 at the top, the newest
// reading on the right. `count` readings fill the width, so a short history
// grows in from the right rather than stretching.
Canvas {
  id: root

  property var values: []
  property int count: 120
  property color color: "white"
  property real fillOpacity: 0.18
  property real lineWidth: 1.5
  // A faint line at 50%, for graphs big enough to read a level off.
  property bool midline: false
  property color midlineColor: "white"

  onValuesChanged: requestPaint()
  onColorChanged: requestPaint()
  onWidthChanged: requestPaint()
  onHeightChanged: requestPaint()

  // Canvas takes CSS color strings; a QML color with alpha doesn't convert.
  function css(c, alpha) {
    return "rgba(" + Math.round(c.r * 255) + "," + Math.round(c.g * 255) + "," + Math.round(c.b * 255) + "," + alpha + ")"
  }

  onPaint: {
    var ctx = getContext("2d")
    ctx.reset()
    var w = width, h = height
    if (w <= 0 || h <= 0) return
    if (midline) {
      ctx.strokeStyle = css(midlineColor, 0.12)
      ctx.lineWidth = 1
      ctx.beginPath()
      ctx.moveTo(0, Math.round(h / 2) + 0.5)
      ctx.lineTo(w, Math.round(h / 2) + 0.5)
      ctx.stroke()
    }
    var v = values.slice(-count)
    if (v.length === 0) return
    // A single reading draws as a short flat line at the right edge.
    if (v.length === 1) v = [v[0], v[0]]
    var step = w / Math.max(1, count - 1)
    var x0 = w - (v.length - 1) * step
    var pad = lineWidth / 2
    function y(p) { return pad + (h - 2 * pad) * (1 - Math.max(0, Math.min(100, p)) / 100) }

    ctx.beginPath()
    ctx.moveTo(x0, y(v[0]))
    for (let i = 1; i < v.length; i++) ctx.lineTo(x0 + i * step, y(v[i]))
    ctx.lineTo(w, h)
    ctx.lineTo(x0, h)
    ctx.closePath()
    ctx.fillStyle = css(color, fillOpacity)
    ctx.fill()

    ctx.beginPath()
    ctx.moveTo(x0, y(v[0]))
    for (let j = 1; j < v.length; j++) ctx.lineTo(x0 + j * step, y(v[j]))
    ctx.strokeStyle = css(color, 1)
    ctx.lineWidth = lineWidth
    ctx.lineJoin = "round"
    ctx.stroke()
  }
}
