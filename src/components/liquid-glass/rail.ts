// The sidebar stays translucent while moving. Refract the real backdrop instead of
// rasterizing a second set of glyphs or covering the live background with opaque frost.
const maps = new Map<string, string>()
export function sizeRail(base: HTMLElement, width: number, height: number) {
  if (base.style.width === width + 'px' && base.style.height === height + 'px') return
  base.style.width = width + 'px'
  base.style.height = height + 'px'
  const map = base.querySelector('feImage')
  const filter = base.querySelector('filter')
  if (!map || !filter || !CSS.supports('backdrop-filter', 'url(#lens)')) return

  // Encode the normal of a capsule in R/G. The rim bends the light for ~7px,
  // then eases to neutral so text stays sharp. Rebuild only on a size change.
  const key = Math.ceil(width) + 'x' + Math.ceil(height)
  const cached = maps.get(key)
  if (cached) {
    map.setAttribute('href', cached)
    base.style.backdropFilter = 'url(#' + filter.id + ')'
    return
  }
  const canvas = document.createElement('canvas')
  const w = (canvas.width = Math.ceil(width))
  const h = (canvas.height = Math.ceil(height))
  const ctx = canvas.getContext('2d', { willReadFrequently: true })
  if (!ctx) return
  const pixels = ctx.createImageData(w, h)
  const radius = Math.min(w, h) / 2
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const dx = x + 0.5 - Math.max(radius, Math.min(w - radius, x + 0.5))
      const dy = y + 0.5 - Math.max(radius, Math.min(h - radius, y + 0.5))
      const distance = Math.hypot(dx, dy)
      const depth = Math.max(0, radius - distance)
      const bend = depth < 7 ? (Math.sin((depth * Math.PI) / 7) * 112) / Math.max(distance, 1) : 0
      const i = (w * y + x) * 4
      pixels.data[i] = 128 - dx * bend
      pixels.data[i + 1] = 128 - dy * bend
      pixels.data[i + 3] = 255
    }
  }
  ctx.putImageData(pixels, 0, 0)
  const pixelsURL = canvas.toDataURL()
  if (maps.size >= 48) maps.delete(maps.keys().next().value!)
  maps.set(key, pixelsURL)
  map.setAttribute('href', pixelsURL)
  base.style.backdropFilter = 'url(#' + filter.id + ')'
}

// A click can mount a whole new page. Hand the spring's transform samples to the
// compositor so a busy JS frame doesn't strand the lens between two rows.
export function slideRail(base: HTMLElement, x: number, y: number, done: () => void) {
  const from = new DOMMatrixReadOnly(getComputedStyle(base).transform)
  const distance = Math.hypot(x - from.m41, y - from.m42)
  const travel = Math.min(1, distance / 95)
  const frames = Array.from({ length: 49 }, (_, i) => {
    const t = i / 48
    const u = 8 * t
    // Critically damped response, normalized so the last pixel lands exactly.
    const progress = (1 - (1 + u) * Math.exp(-u)) / (1 - 9 * Math.exp(-8))
    const stretch = travel * 1.85 * u * u * Math.exp(-u) * (1 - t * t)
    const blend = (a: number, b: number) => a + (b - a) * progress
    const sx = blend(from.a, 1) + 0.024 * stretch
    const sy = blend(from.d, 1) + 0.19 * stretch
    return { transform: `translate3d(${blend(from.m41, x)}px,${blend(from.m42, y)}px,0) scale(${sx},${sy})` }
  })
  const a = base.animate(frames, { duration: 325 + 95 * travel, easing: 'linear', fill: 'both' })
  a.onfinish = done
  return a
}
