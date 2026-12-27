export const finishes = { black: 'Чёрный', graphite: 'Графит', silver: 'Серебро' }

// Coordinates are in the 500 × 400 view box of the turntable. The arm is a rigid
// link from the pivot to the stylus. Its tip must stay on the playable annulus.
export function armDegrees(elapsed, duration) {
  const part = Number.isFinite(elapsed) && Number.isFinite(duration) && duration > 0
    ? Math.max(0, Math.min(1, elapsed / duration))
    : 0
  const dx = 205 - 430, dy = 200 - 66
  const distance = Math.hypot(dx, dy), length = 196, radius = 167 - 92 * part
  const cosine = (distance ** 2 + length ** 2 - radius ** 2) / (2 * distance * length)
  return (Math.atan2(dy, dx) - Math.acos(cosine)) * 180 / Math.PI
}
