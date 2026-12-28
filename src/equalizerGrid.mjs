export const frequencies = [32, 56, 100, 180, 320, 560, 1000, 1800, 3200, 5600, 10000, 16000]
export const extendedSizes = [10, 15, 31]
const centers = {
  6: frequencies.filter((_, i) => i % 2 === 0),
  12: frequencies,
  10: [31.5, 63, 125, 250, 500, 1000, 2000, 4000, 8000, 16000],
  15: [25, 40, 63, 100, 160, 250, 400, 630, 1000, 1600, 2500, 4000, 6300, 10000, 16000],
  31: [20, 25, 31.5, 40, 50, 63, 80, 100, 125, 160, 200, 250, 315, 400, 500, 630, 800,
    1000, 1250, 1600, 2000, 2500, 3150, 4000, 5000, 6300, 8000, 10000, 12500, 16000, 20000],
}
const q = { 6: 1.1, 10: 1.414, 12: 1.1, 15: 2.145, 31: 4.318 }

export function hasGrid(eq, size) {
  const values = eq?.grids?.[size]
  return extendedSizes.includes(size) && Array.isArray(values) && values.length === size &&
    values.every((v) => Number.isFinite(v) && Math.abs(v) <= 12)
}

export function graphic(eq) {
  const size = hasGrid(eq, eq.activeGrid) ? eq.activeGrid : eq.bands === 6 ? 6 : 12
  const gains = size === 12 ? eq.gains : size === 6 ? eq.gains.filter((_, i) => i % 2 === 0) : eq.grids[size]
  return { size, hz: centers[size], gains, q: q[size] }
}

function project(hz, gains, size) {
  return centers[size].map((f) => {
    const right = hz.findIndex((v) => v >= f)
    if (right < 0) return gains.at(-1)
    if (right === 0) return gains[0]
    const fraction = Math.log(f / hz[right - 1]) / Math.log(hz[right] / hz[right - 1])
    return Math.round(gains[right - 1] + fraction * (gains[right] - gains[right - 1]))
  })
}

// Keep the original twelve values intact when opening an advanced grid.
// Project the displayed curve once. Later visits restore its own edits.
export function chooseGrid(eq, size) {
  if (size === 6 || size === 12) return { activeGrid: undefined, bands: size }
  if (!extendedSizes.includes(size)) return {}
  if (hasGrid(eq, size)) return { activeGrid: size }
  const { hz, gains } = graphic(eq)
  return { activeGrid: size, grids: { ...eq.grids, [size]: project(hz, gains, size) } }
}

export function presetChange(eq, gains) {
  const { size } = graphic(eq)
  return extendedSizes.includes(size) ? { grids: { ...eq.grids, [size]: project(frequencies, gains, size) } } : { gains }
}

export function graphicChange(eq, index, value) {
  const { size, gains } = graphic(eq)
  const replace = (list, target) => list.map((v, i) => i === target ? value : v)
  return extendedSizes.includes(size)
    ? { grids: { ...eq.grids, [size]: replace(gains, index) } }
    : { gains: replace(eq.gains, size === 6 ? 2 * index : index) }
}
