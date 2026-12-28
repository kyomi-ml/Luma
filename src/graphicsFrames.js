import { createFabricRenderer } from './fabric-renderer'
import { createRibbon } from './ribbon'

// At 60 / 120 / 144 Hz the active path draws on every first / second / second
// refresh. Background drift and power saving can skip additional refreshes.
const frameInterval = (eco, quiet = false) => (eco ? 31 : quiet ? 22 : 11)

function createMeter(canvas) {
  const ctx = canvas.getContext('2d')
  if (!ctx) return null
  const bars = Array.from({ length: 100 }, (_, i) => Math.floor(2 ** (i / 13)))
  const current = new Float32Array(bars.length)
  ctx.fillStyle = '#eee'
  return {
    draw(bins, dt) {
      // Smooth between analyser samples. A busy main thread can delay a sample,
      // but never holds the render loop waiting for it.
      const attack = 1 - Math.exp(-dt * 44)
      const decay = dt || bins ? 1 - Math.exp(-dt * 28) : 1
      let settling = false
      ctx.clearRect(0, 0, 800, 106)
      for (let i = 0; i < bars.length; i++) {
        const target = bins?.[bars[i]] || 0
        current[i] += (target - current[i]) * (target > current[i] ? attack : decay)
        if (current[i] > 0.5) settling = true
        const height = current[i] * 0.39 + 2
        ctx.fillRect(i * 8, 106 - height, 5, height)
      }
      return settling
    },
  }
}

// The same clock runs on an OffscreenCanvas or on the WebView fallback. No DOM reads here.
export function createFrames(canvas, kind, notify) {
  const fabric = kind === 'fabric'
  const meter = kind === 'spectrum'
  const create = fabric ? createFabricRenderer : meter ? createMeter : createRibbon
  const contextLost = meter ? 'contextlost' : 'webglcontextlost'
  const contextRestored = meter ? 'contextrestored' : 'webglcontextrestored'
  let renderer,
    bins,
    layout,
    frame = null
  let visible = false,
    motion = true,
    eco = false,
    playing = false,
    painted = false
  let x = 0.4,
    y = 0.6,
    tx = x,
    ty = y,
    time = 0
  let speed = 0.18,
    level = 0,
    bass = 0,
    sampling = false,
    sampled = 0
  let width = 0,
    height = 0,
    resizing = false,
    dirty = false
  let last = 0,
    activity = 0

  function pause() {
    if (frame !== null) cancelAnimationFrame(frame)
    frame = null
    last = 0
  }
  function schedule() {
    if (frame === null && visible && renderer && layout) frame = requestAnimationFrame(draw)
  }
  function size() {
    // Stretch the last buffer through small drag-resizes. Keep lens positions in
    // CSS pixels current, and allocate the final size in the frame that paints it.
    const scale = fabric ? (eco ? 0.32 : 0.44) : 1
    const ratio = Math.min(scale, Math.sqrt(680000 / (layout.width * layout.height)))
    const w = Math.max(1, Math.round(layout.width * ratio))
    const h = Math.max(1, Math.round(layout.height * ratio))
    const changed = Math.abs(width - w) > width * 0.2 || Math.abs(height - h) > height * 0.2
    if (!resizing || changed) {
      width = w
      height = h
    }
    renderer.resize(width, height, layout)
    dirty = false
  }
  function draw(now) {
    frame = null
    const idle = now - activity
    if (!meter && !dirty && eco && idle > 4200) return pause()
    // Align to refresh ticks. Timers followed by rAF introduced a variable extra
    // frame on every draw, especially while dragging or scrolling the library.
    const quiet = fabric ? idle > 900 : !meter && !playing
    const minGap = frameInterval(eco, quiet)
    if (last && now - last < minGap) return schedule()
    const dt = last ? Math.min(0.064, (now - last) / 1000) : 0
    if (meter) dirty = false
    else if (dirty) size()
    last = now
    let running = motion
    if (fabric) {
      const blend = 1 - Math.exp(-dt * 6.8)
      x += (tx - x) * blend
      y += (ty - y) * blend
      time += dt
      renderer.draw(x, y, time, 0.75)
    } else {
      if (motion && playing && !sampling && now - sampled >= (meter ? 20 : 30)) {
        sampling = true
        sampled = now
        notify('sample')
      }
      if (meter) {
        const settling = renderer.draw(bins, dt)
        running = motion && (playing || settling)
      } else {
        level += (bass - level) * (1 - Math.exp(-dt * 8))
        speed += ((playing ? 0.52 : 0.18) - speed) * (1 - Math.exp(-dt * 4))
        time += dt * (speed + 0.19 * level)
        renderer.draw(time, level)
      }
    }
    if (!painted) {
      painted = true
      notify('painted')
    }
    if (running || dirty) schedule()
    else last = 0
  }
  function update(data) {
    if ('bins' in data) {
      sampling = false
      if (!data.bins || !playing || !motion || !visible) return
      bins = data.bins
      if (!meter) {
        bass = 0
        for (let i = 1; i < bins.length; i++) bass += bins[i] / (255 * (bins.length - 1))
      }
      return
    }
    activity = performance.now()
    if ('x' in data) {
      tx = data.x
      ty = data.y
    }
    if ('visible' in data) visible = data.visible
    if ('motion' in data) {
      if (motion !== data.motion) pause()
      motion = data.motion
      eco = data.eco
      playing = data.playing
      if (!playing) {
        bass = 0
        bins = null
      }
    }
    if ('resizing' in data) {
      if (resizing && !data.resizing) dirty = true
      resizing = data.resizing
    }
    if (data.layout) {
      layout = data.layout
      dirty = true
    }
    if (!visible) pause()
    else if (motion || dirty || !painted) schedule()
  }
  function lost(e) {
    if (!meter) e.preventDefault()
    pause()
    renderer = null
    painted = false
    notify('lost')
  }
  function restore() {
    renderer = create(canvas)
    if (!renderer) return notify('unavailable')
    dirty = true
    notify('ready')
    schedule()
  }
  canvas.addEventListener(contextLost, lost)
  canvas.addEventListener(contextRestored, restore)
  restore()
  return {
    update,
    dispose() {
      pause()
      canvas.removeEventListener(contextLost, lost)
      canvas.removeEventListener(contextRestored, restore)
      if (meter) return
      renderer?.dispose()
      // Workers release their contexts on termination. A detached fallback
      // canvas should not evict other active contexts while waiting for GC.
      if (renderer && canvas.isConnected === false) {
        canvas.getContext('webgl2')?.getExtension('WEBGL_lose_context')?.loseContext()
      }
    },
  }
}
