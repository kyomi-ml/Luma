import { tr } from './uiText.mjs'

export const posterWidth = 1080
export const posterHeight = 1350
export const maxBytes = 2 * 1024 * 1024

// The preview is the original canvas. Save exactly those pixels at a fixed size, at any Windows DPI.
export function drawReplay(c, card) {
  const white = '#f9f8ff',
    secondary = '#ccd1e7',
    accent = '#b7eee4'
  function text(value, x, y, size, weight = 500, color = white, width = 930, align = 'left') {
    c.font = weight + ' ' + size + 'px "Segoe UI", sans-serif'
    c.textAlign = align
    c.fillStyle = color
    c.fillText(value, x, y, width)
  }
  const light = c.createRadialGradient(950, 200, 0, 950, 200, 1100)
  light.addColorStop(0, '#4b527a')
  light.addColorStop(0.58, '#212339')
  light.addColorStop(1, '#10111c')
  c.fillStyle = light
  c.fillRect(0, 0, posterWidth, posterHeight)
  for (let i = 0; i < 13; i++) {
    c.beginPath()
    c.lineWidth = i === 12 ? 4 : 2
    c.strokeStyle = i === 12 ? '#bbf6ed99' : '#dfe9ff2b'
    c.arc(1070, 245, 114 + 23 * i, 0, Math.PI * 2)
    c.stroke()
  }
  text('noctlume', 74, 103, 45, 600)
  text('REPLAY', 1002, 103, 36, 700, white, 200, 'right')
  text(card.label, 74, 262, 63, 600, accent, 805)
  text(card.headline, 63, 476, 161, 700, white, 820)
  text(card.caption, 74, 542, 43, 500, secondary)
  c.fillStyle = '#ffffff30'
  c.fillRect(74, 620, 928, 2)
  card.metrics.forEach(([value, label], index) => {
    const x = 74 + index * 313
    text(value, x, 744, 72, 600, white, 296)
    text(label, x, 800, 32, 500, secondary, 300)
  })
  text(tr('Запуски по часам'), 74, 930, 40, 600)
  text(card.peak, 1002, 930, 33, 600, accent, 440, 'right')
  const max = Math.max(...card.hours)
  card.hours.forEach((value, hour) => {
    const x = 74 + hour * 39
    c.fillStyle = '#ffffff12'
    c.fillRect(x, 980, 30, 173)
    if (value) {
      const height = Math.max(2, Math.round((173 * value) / max))
      c.fillStyle = value === max ? accent : '#b3bde5'
      c.fillRect(x, 1153 - height, 30, height)
    }
    if (hour % 6 === 0 || hour === 23) {
      text(String(hour).padStart(2, '0'), x + 15, 1207, 31, 500, secondary, 50, 'center')
    }
  })
  text(card.footer, 74, 1295, 31, 500, secondary)
}

export async function replayPNG(canvas) {
  const blob = await new Promise((resolve) => canvas.toBlob(resolve, 'image/png'))
  if (blob?.type !== 'image/png' || !blob.size || blob.size > maxBytes) throw Error('PNG')
  return new Uint8Array(await blob.arrayBuffer())
}
