// Individual angles, lengths and tips give the mark its uneven pulse.
// The same outline drives the Windows icon, web artwork and Replay canvas.
const rays = [
  [-94, 92, 8, -2, 7],
  [-69, 69, 7, 5, -3],
  [-46, 88, 10.7, -5, 2],
  [-20, 78, 7.8, -4, 5],
  [5, 91, 9, 5, 7],
  [32, 67, 7.2, -4, -1],
  [57, 94, 10, -4, 7],
  [84, 79, 7, 4, 0],
  [112, 92, 8, -2, 7],
  [138, 74, 8, -4, 4],
  [160, 90, 9, -3, 1],
  [187, 72, 8, 2, 1],
  [211, 93, 9.3, 1, 1],
  [239, 76, 6.6, -2, 5],
]

export function drawSignal(pen) {
  function point(angle, radius, offset = 0) {
    const t = (angle * Math.PI) / 180
    const x = radius * Math.cos(t) - offset * Math.sin(t)
    const y = radius * Math.sin(t) + offset * Math.cos(t)
    return [128 + x * 1.015, 128 + y * 1.015]
  }
  pen.moveTo(...point(rays[0][0], 41, -6.8))
  for (const [i, [angle, length, width, cut, lean]] of rays.entries()) {
    const next = rays[i + 1]?.[0] ?? rays[0][0] + 360
    const at = (r, offset) => point(angle, r, offset)
    pen.lineTo(...at(length - 4, lean - width))
    pen.quadraticCurveTo(...at(length, lean - width), ...at(length, lean - width + 3.4))
    pen.lineTo(...at(length + cut, lean + width - 3.4))
    pen.quadraticCurveTo(...at(length + cut, lean + width), ...at(length + cut - 4, lean + width))
    pen.lineTo(...at(41, 6.8))
    pen.quadraticCurveTo(...point((angle + next) / 2, 33), ...point(next, 41, -6.8))
  }
  pen.closePath()
}
