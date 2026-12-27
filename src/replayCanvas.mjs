import { tr } from './uiText.mjs'

export const posterWidth = 1080
export const posterHeight = 1350
export const maxBytes = 2 * 1024 * 1024

// The preview is the original canvas. Save exactly those pixels at a fixed size, at any Windows DPI.
export function drawReplay(c, card) {
  function text(value, x, y, size, weight = 500, color = '#fafafa', width = 930, align = 'left') {
    c.font = weight + ' ' + size + 'px "Segoe UI Variable Text", "Segoe UI", sans-serif'
    c.textAlign = align
    c.fillStyle = color
    c.fillText(value, x, y, width)
  }
  function gradient(fill, stops) {
    for (const [at, color] of stops) fill.addColorStop(at, color)
    return fill
  }
  function light(x, y, r, color) {
    c.fillStyle = gradient(c.createRadialGradient(x, y, 0, x, y, r), [
      [0, color],
      [1, '#ffffff00'],
    ])
    c.fillRect(0, 0, posterWidth, posterHeight)
  }
  function shape(fill, stroke, weight = 2) {
    if (fill) {
      c.fillStyle = fill
      c.fill()
    }
    if (stroke) {
      c.lineWidth = weight
      c.strokeStyle = stroke
      c.stroke()
    }
  }
  function rect(x, y, w, h, r, fill, stroke) {
    c.beginPath()
    c.roundRect(x, y, w, h, r)
    shape(fill, stroke)
  }
  function disc(x, y, r, fill, stroke, width) {
    c.beginPath()
    c.arc(x, y, r, 0, 2 * Math.PI)
    shape(fill, stroke, width)
  }
  function glass(y, h) {
    const surface = gradient(c.createLinearGradient(56, y, 860, y + h), [
      [0, '#ffffff26'],
      [0.36, '#ffffff0d'],
      [0.83, '#ffffff16'],
      [1, '#ffffff09'],
    ])
    const edge = gradient(c.createLinearGradient(105, y, 320, y + h), [
      [0, '#ffffff88'],
      [0.25, '#ffffff28'],
      [0.75, '#ffffff12'],
      [1, '#ffffff38'],
    ])
    rect(56, y, 968, h, 47, surface, edge)
  }

  c.fillStyle = '#0c0c0c'
  c.fillRect(0, 0, posterWidth, posterHeight)
  light(115, -180, 810, '#ffffff44')
  light(-160, 820, 575, '#ffffff24')
  light(1050, 1220, 695, '#ffffff22')

  // Brushed vinyl. Thin alternating grooves follow the two reflected light sources.
  const x = 952,
    y = 257
  const rim = gradient(c.createLinearGradient(622, 40, 1000, 615), [
    [0, '#fbfbfb'],
    [0.23, '#818181'],
    [0.72, '#343434'],
    [1, '#dadada'],
  ])
  const record = gradient(c.createConicGradient(0, x, y), [
    [0, '#111111'],
    [0.13, '#292929'],
    [0.21, '#909090'],
    [0.27, '#232323'],
    [0.42, '#030303'],
    [0.59, '#222222'],
    [0.69, '#a0a0a0'],
    [0.75, '#272727'],
    [1, '#111111'],
  ])
  disc(x, y, 371, '#0c0c0c', rim, 5)
  disc(x, y, 359, record, '#ffffff45')
  for (let r = 138; r < 359; r += 6) {
    disc(x, y, r, null, '#ffffff28', 2)
    disc(x, y, r + 3, null, '#00000066', 2)
  }
  disc(x, y, 130, '#121212', '#ffffff4a')
  disc(x, y, 113, rim, '#000000')
  disc(x, y, 31, '#ffffff40', '#ffffff55')
  disc(x, y, 13, '#0c0c0c')
  // Shade only the edge of the disc behind type. This keeps long totals readable.
  c.fillStyle = gradient(c.createLinearGradient(570, 0, 865, 0), [
    [0, '#0c0c0c00'],
    [0.42, '#0c0c0c96'],
    [1, '#0c0c0c00'],
  ])
  c.fillRect(570, 0, 295, 665)

  // The crescent and five levels of the noctlume mark.
  c.save()
  c.translate(51, 40)
  c.scale(0.39, 0.39)
  c.beginPath()
  // The two SVG arcs from public/noctlume.svg in canvas centre coordinates.
  c.arc(131.49, 126.76, 86, -1.342, 0.286, true)
  c.arc(143.67, 119.65, 77, 0.419, -1.475)
  shape('#fafafa')
  c.lineCap = 'round'
  for (const [x, top, bottom] of [
    [103, 118, 136],
    [125, 92, 162],
    [147, 70, 184],
    [169, 104, 150],
    [191, 116, 138],
  ]) {
    c.beginPath()
    c.moveTo(x, top)
    c.lineTo(x, bottom)
    shape(null, '#fafafa', 13)
  }
  c.restore()
  text('noctlume', 158, 105, 47, 650)
  rect(396, 58, 158, 58, 29, '#ffffff0e', '#ffffff42')
  text('REPLAY', 475, 98, 30, 650, '#eeeeee', 125, 'center')

  text(card.label, 69, 246, 48, 550, '#dfdfdf', 505)
  text(card.headline, 59, 432, 158, 700, '#ffffff', 807)
  text(card.caption, 69, 511, 44, 500, '#d7d7d7', 720)

  glass(605, 208)
  card.metrics.forEach(([value, label], index) => {
    const cx = 218 + index * 322
    if (index) {
      c.fillStyle = '#ffffff30'
      c.fillRect(cx - 162, 654, 2, 110)
    }
    text(value, cx, 707, 76, 650, '#ffffff', 281, 'center')
    text(label, cx, 766, 32, 500, '#e1e1e1', 281, 'center')
  })

  glass(842, 396)
  text(tr('Запуски по часам'), 95, 925, 39, 600, '#fafafa', 435)
  text(card.peak, 984, 925, 34, 500, '#dddddd', 434, 'right')
  const max = Math.max(...card.hours)
  const silver = gradient(c.createLinearGradient(0, 976, 0, 1143), [
    [0, '#f2f2f2'],
    [1, '#909090'],
  ])
  card.hours.forEach((value, hour) => {
    const x = 97 + hour * 37.5
    rect(x, 973, 24, 167, 12, '#ffffff0d')
    if (value) {
      const height = Math.max(6, Math.round((167 * value) / max))
      rect(x, 1140 - height, 24, height, 12, value === max ? '#ffffff' : silver)
    }
    if (hour % 6 === 0 || hour === 23) {
      text(String(hour).padStart(2, '0'), x + 12, 1196, 32, 500, '#d6d6d6', 54, 'center')
    }
  })
  text(card.footer, 540, 1305, 30, 500, '#c6c6c6', 935, 'center')
}

export async function replayPNG(canvas) {
  const blob = await new Promise((resolve) => canvas.toBlob(resolve, 'image/png'))
  if (blob?.type !== 'image/png' || !blob.size || blob.size > maxBytes) throw Error('PNG')
  return new Uint8Array(await blob.arrayBuffer())
}
