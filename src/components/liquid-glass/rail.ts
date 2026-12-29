import { SPRINGS, clamp, stepSpring } from './engine'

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
export function slideRail(
  base: HTMLElement,
  x: number,
  y: number,
  done: () => void,
  from = new DOMMatrixReadOnly(getComputedStyle(base).transform),
  vertical = true,
) {
  const distance = Math.hypot(x - from.m41, y - from.m42)
  const travel = Math.min(1, distance / 95)
  const maxX = vertical ? 0.024 : 0.19
  const maxY = vertical ? 0.19 : 0.024
  const frames = Array.from({ length: 49 }, (_, i) => {
    const t = i / 48
    const u = 8 * t
    // Critically damped response, normalized so the last pixel lands exactly.
    const progress = (1 - (1 + u) * Math.exp(-u)) / (1 - 9 * Math.exp(-8))
    const stretch = travel * 1.85 * u * u * Math.exp(-u) * (1 - t * t)
    const blend = (a: number, b: number) => a + (b - a) * progress
    // A reversal starts with the stretch already on screen. Don't add a second
    // full stretch to it, even when the user reverses several times per second.
    const sx = blend(from.a, 1) + clamp(1 + maxX - from.a, 0, maxX) * stretch
    const sy = blend(from.d, 1) + clamp(1 + maxY - from.d, 0, maxY) * stretch
    return { transform: `translate3d(${blend(from.m41, x)}px,${blend(from.m42, y)}px,0) scale(${sx},${sy})` }
  })
  base.style.transform = frames[frames.length - 1].transform
  const duration = distance < 4 ? 180 : 325 + 95 * travel
  const a = base.animate(frames, { duration, easing: 'linear', fill: 'backwards' })
  a.onfinish = done
  return a
}

type Row = { el: HTMLElement; x: number; y: number; w: number; h: number }

// Section navigation keeps native buttons with aria-current. Only the
// explicitly marked buttons participate in the same spring as GlassTabs.
const railItem = '[role="radio"], [role="tab"], [data-glass-rail-item]'

// The real backdrop stays in the same refracting element from the first press
// through rest. Only the drag needs script frames. A click runs on the compositor
// even while the next page mounts or the shared WebGL shaders are still loading.
export function installRail(root: HTMLElement, base: HTMLElement, vertical: boolean, hold: number) {
  const life = new AbortController()
  const { signal } = life
  const touchAction = root.style.touchAction
  root.style.touchAction = vertical ? 'pan-x' : 'pan-y'
  const reduced = window.matchMedia('(prefers-reduced-motion: reduce)')
  const axis = vertical ? 'y' : 'x'
  const position = { x: 0, v: 0 }
  const press = { x: 0, v: 0 }
  let rows: Row[] = []
  let selection: Row | undefined
  let flight: Animation | null = null
  let gesture: AbortController | null = null
  let holdTimer = 0
  let raf = 0
  let last = 0
  let goal = 0
  let skipClick = false
  let byKey = false

  // Keep the option geometry in the rail's local CSS pixels. A resize can be
  // delivered halfway through a non-uniform transform of the app shell.
  function space() {
    const rect = root.getBoundingClientRect()
    const style = getComputedStyle(root)
    const borderBox = style.boxSizing === 'border-box'
    const sx = (borderBox ? parseFloat(style.width) : root.offsetWidth) / (rect.width || 1)
    const sy = (borderBox ? parseFloat(style.height) : root.offsetHeight) / (rect.height || 1)
    const left = root.scrollLeft - root.clientLeft
    const top = root.scrollTop - root.clientTop
    const x = (n: number) => (n - rect.left) * sx + left
    const y = (n: number) => (n - rect.top) * sy + top
    return { x, y, sx, sy }
  }
  function measure() {
    const { x, y, sx, sy } = space()
    rows = Array.from(root.querySelectorAll<HTMLElement>(railItem), (el) => {
      const rect = el.getBoundingClientRect()
      return { el, x: x(rect.left + rect.width / 2), y: y(rect.top + rect.height / 2), w: rect.width * sx, h: rect.height * sy }
    }).filter((row) => row.w >= 2 && row.h >= 2)
  }
  function finish() {
    flight = null
    delete root.dataset.glassMoving
    delete root.dataset.glassTraveling
  }
  function stopDrag() {
    gesture?.abort()
    gesture = null
    clearTimeout(holdTimer)
    cancelAnimationFrame(raf)
    raf = last = 0
  }
  function interrupt() {
    if (!flight) return
    const transform = getComputedStyle(base).transform
    flight.onfinish = null
    flight.cancel()
    flight = null
    base.style.transform = transform
  }
  function sync(slide: boolean) {
    const next = rows.find((row) => row.el.querySelector('[data-glass-highlight]'))
    if (gesture && next === selection) return
    if (gesture) skipClick = true
    stopDrag()
    interrupt()
    let from = slide && !byKey && !reduced.matches && selection ? new DOMMatrixReadOnly(base.style.transform) : null
    // Narrow layouts have unequal button widths. Account for the new size
    // around the pill's center so the first frame keeps its exact bounds.
    if (from && selection && next && (selection.w !== next.w || selection.h !== next.h)) {
      from = new DOMMatrixReadOnly([
        from.a * selection.w / next.w, 0, 0, from.d * selection.h / next.h,
        from.m41 + (selection.w - next.w) / 2, from.m42 + (selection.h - next.h) / 2,
      ])
    }
    byKey = false
    selection = next
    if (!next) {
      delete root.dataset.glassRail
      finish()
      return
    }
    const x = next.x - next.w / 2
    const y = next.y - next.h / 2
    sizeRail(base, next.w, next.h)
    if (!('glassRail' in root.dataset)) root.dataset.glassRail = ''
    if (from && (Math.hypot(x - from.m41, y - from.m42) > 0.05 || Math.abs(1 - from.d) > 0.001 || Math.abs(1 - from.a) > 0.001)) {
      root.dataset.glassMoving = ''
      root.dataset.glassTraveling = ''
      flight = slideRail(base, x, y, finish, from, vertical)
    } else {
      base.style.transform = `translate3d(${x}px,${y}px,0)`
      finish()
    }
  }
  function layout() {
    const previous = rows
    measure()
    if (
      rows.length === previous.length &&
      rows.every((r, i) => {
        const p = previous[i]
        return p.el === r.el && Math.max(Math.abs(p.x - r.x), Math.abs(p.y - r.y), Math.abs(p.w - r.w), Math.abs(p.h - r.h)) < 0.1
      })
    ) {
      rows = previous
      return
    }
    sync(false)
  }
  function tick(now: number) {
    raf = 0
    if (!selection || !gesture) return
    const dt = last ? Math.min((now - last) / 1000, 0.05) : 1 / 120
    last = now
    const moving = stepSpring(position, goal, SPRINGS.drag, dt)
    const stretching = stepSpring(press, Math.min(1, Math.abs(position.v) / 1100 + 0.38), { omega: 36, zeta: 1 }, dt)
    const x = (vertical ? selection.x : position.x) - selection.w / 2
    const y = (vertical ? position.x : selection.y) - selection.h / 2
    const stretch = clamp(press.x)
    const sx = 1 + (vertical ? 0.024 : 0.2) * stretch
    const sy = 1 + (vertical ? 0.2 : 0.024) * stretch
    base.style.transform = `translate3d(${x}px,${y}px,0) scale(${sx},${sy})`
    if (moving || stretching) raf = requestAnimationFrame(tick)
    else last = 0
  }
  function wake() {
    if (!raf) raf = requestAnimationFrame(tick)
  }
  function begin(e: PointerEvent) {
    if (!e.isPrimary || e.button !== 0 || gesture || reduced.matches || !selection) return
    const option = e.target instanceof Element && e.target.closest(railItem)
    if (!option || option.matches(':disabled, [aria-disabled=true], [data-disabled]')) return
    byKey = skipClick = false
    stopDrag()
    interrupt()
    const current = new DOMMatrixReadOnly(base.style.transform)
    position.x = goal = vertical ? current.m42 + selection.h / 2 : current.m41 + selection.w / 2
    press.x = clamp(((vertical ? current.d : current.a) - 1) / 0.2)
    position.v = press.v = 0

    let spaceOf = space()
    let client = vertical ? e.clientY : e.clientX
    const down = spaceOf[axis](client)
    const centers = rows.map((row) => row[axis])
    const min = Math.min(...centers)
    const max = Math.max(...centers)
    const nearest = (at: number) => rows.reduce((a, b) => (Math.abs(a[axis] - at) <= Math.abs(b[axis] - at) ? a : b))
    let moved = false
    const follow = () => {
      const now = spaceOf[axis](client)
      if (!moved && Math.abs(now - down) < 4) return
      moved = true
      clearTimeout(holdTimer)
      goal = clamp(now, min, max)
      wake()
    }
    function release(event?: PointerEvent) {
      if (event && event.pointerId !== e.pointerId) return
      const dragged = moved && event?.type === 'pointerup'
      skipClick = event?.type !== 'pointerup' || moved
      stopDrag()
      // The following native click (or the explicit one for a drag) may commit
      // the selection. If no selection changed, settle back on the current row.
      raf = requestAnimationFrame(() => sync(true))
      if (dragged) {
        const { el } = nearest(goal)
        if (el !== selection?.el && !el.matches(':disabled, [aria-disabled=true], [data-disabled]')) {
          el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }))
          el.click()
        }
      }
    }
    gesture = new AbortController()
    const options = { signal: gesture.signal }
    window.addEventListener(
      'pointermove',
      (event) => {
        if (event.pointerId !== e.pointerId) return
        client = vertical ? event.clientY : event.clientX
        follow()
      },
      options,
    )
    window.addEventListener(
      'scroll',
      (event) => {
        if (!(event.target instanceof Node) || !event.target.contains(root)) return
        spaceOf = space()
        follow()
      },
      { ...options, passive: true, capture: true },
    )
    window.addEventListener('pointerup', release, options)
    window.addEventListener('pointercancel', release, options)
    window.addEventListener('blur', () => release(), options)
    window.addEventListener('window-zoom-start', () => release(), options)
    if (selection.el !== option) {
      holdTimer = window.setTimeout(() => {
        goal = nearest(down)[axis]
        wake()
      }, hold)
    }
    root.dataset.glassMoving = ''
    root.dataset.glassTraveling = ''
    wake()
  }

  root.addEventListener('pointerdown', begin, { signal })
  root.addEventListener(
    'keydown',
    () => {
      byKey = true
    },
    { capture: true, signal },
  )
  root.addEventListener(
    'dragstart',
    (e) => {
      if (gesture) e.preventDefault()
    },
    { signal },
  )
  root.addEventListener(
    'click',
    (e) => {
      if (skipClick && e.detail > 0) {
        e.preventDefault()
        e.stopPropagation()
      }
    },
    { capture: true, signal },
  )
  window.addEventListener('window-zoom-end', layout, { signal })
  const resize = new ResizeObserver(layout)
  const observe = () => {
    // The initial notification arrives after layout and before paint. Forcing
    // a style/layout pass during React's mount would block the first frame.
    resize.disconnect()
    resize.observe(root)
    for (const el of root.querySelectorAll(railItem)) resize.observe(el)
  }
  const children = new MutationObserver(observe)
  children.observe(root, { childList: true })
  observe()
  function dispose() {
    life.abort()
    children.disconnect()
    resize.disconnect()
    stopDrag()
    if (flight) {
      flight.onfinish = null
      flight.cancel()
    }
    finish()
    delete root.dataset.glassRail
    root.style.touchAction = touchAction
  }
  return { sync, dispose }
}
