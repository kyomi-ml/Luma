import { useEffect, useRef } from 'react'
import { createFabricRenderer } from './fabric-renderer'
import { createRibbon } from './ribbon'
import { proceduralCanvases } from './components/liquid-glass/dom-snapshot'
// Stop requesting frames when a canvas is hidden. Resume from the last phase.
function animate(canvas, create, step, motion, scale, eco = false) {
  let activity = performance.now()
  function wake() {
    activity = performance.now()
    if (motion && !frame && !delay) resume()
  }
  window.addEventListener('pointermove', wake, { passive: true })
  window.addEventListener('keydown', wake)
  let renderer,
    frame,
    delay,
    last,
    visible = false,
    width = 0,
    height = 0
  function draw(now) {
    if (document.documentElement.hasAttribute('data-window-zoom')) {
      frame = null
      return
    }
    const dt = last ? Math.min(0.12, (now - last) / 1000) : 0
    last = now
    step(renderer, dt)
    frame = delay = null
    if (!motion) return
    const idle = eco && now - activity > 4200
    if (idle) return
    delay = setTimeout(
      () => {
        delay = null
        if (visible && !document.hidden) frame = requestAnimationFrame(draw)
      },
      scale < 1 ? (eco ? 34 : 24) : eco ? 27 : 13,
    )
  }
  function resume() {
    clearTimeout(delay)
    cancelAnimationFrame(frame)
    last = 0
    if (renderer && visible && !document.hidden && width && height) frame = requestAnimationFrame(draw)
  }
  function resize() {
    if (document.documentElement.hasAttribute('data-window-zoom')) return
    renderer?.resize(width, height)
    resume()
  }
  const size = new ResizeObserver(([entry]) => {
    const rect = entry.contentRect
    const ratio = Math.min(scale, Math.sqrt(680000 / Math.max(1, rect.width * rect.height)))
    width = Math.round(rect.width * ratio)
    height = Math.round(rect.height * ratio)
    resize()
  })
  const view = new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting
    resume()
  })
  function restore() {
    renderer = create(canvas)
    if (renderer && (create === createRibbon || create === createFabricRenderer)) proceduralCanvases.add(canvas)
    canvas.hidden = !renderer
    if (width && height) renderer?.resize(width, height)
    resume()
  }
  function lost(e) {
    e.preventDefault()
    clearTimeout(delay)
    cancelAnimationFrame(frame)
    renderer = null
    canvas.hidden=true
  }
  restore()
  canvas.addEventListener('start', wake)
  size.observe(canvas)
  view.observe(canvas)
  document.addEventListener('visibilitychange', resume)
  window.addEventListener('window-zoom-end', resize)
  canvas.addEventListener('webglcontextlost', lost)
  canvas.addEventListener('webglcontextrestored', restore)
  return () => {
    window.removeEventListener('pointermove', wake)
    window.removeEventListener('keydown', wake)
    size.disconnect()
    canvas.removeEventListener('start', wake)
    view.disconnect()
    clearTimeout(delay)
    cancelAnimationFrame(frame)
    document.removeEventListener('visibilitychange', resume)
    window.removeEventListener('window-zoom-end', resize)
    canvas.removeEventListener('webglcontextlost', lost)
    canvas.removeEventListener('webglcontextrestored', restore)
    proceduralCanvases.delete(canvas)
    renderer?.dispose()
    // Dispose detached GPU contexts even when navigation happens faster than GC.
    queueMicrotask(() => {
      if (!canvas.isConnected) canvas.getContext('webgl2')?.getExtension('WEBGL_lose_context')?.loseContext()
    })
  }
}
export function Fabric({ motion, eco }) {
  const ref = useRef()
  useEffect(() => {
    if (!motion) return
    let x = 0.4,
      y = 0.6,
      tx = x,
      ty = y,
      time = 0
    const pointer = (e) => {
      tx = e.clientX / innerWidth
      ty = 1 - e.clientY / innerHeight
    }
    const stop = animate(
      ref.current,
      createFabricRenderer,
      (renderer, dt) => {
        const blend = 1 - Math.exp(-dt * 6.8)
        x += (tx - x) * blend
        y += (ty - y) * blend
        time += dt
        renderer.draw(x, y, time, 0.75)
      },
      true,
      eco ? 0.32 : 0.44,
      eco,
    )
    window.addEventListener('pointermove', pointer)
    return () => {
      stop()
      window.removeEventListener('pointermove', pointer)
    }
  }, [motion, eco])
  return <div className="fabric">{motion && <canvas ref={ref} />}</div>
}
export function Wave({ playing, motion, engine, eco }) {
  const ref = useRef(),
    active = useRef(playing)
  active.current = playing
  useEffect(() => {
    if (playing) ref.current?.dispatchEvent(new Event('start'))
  }, [playing])
  useEffect(() => {
    let phase = 0,
      level = 0,
      speed = 0.18
    const bins = new Uint8Array(12)
    return animate(
      ref.current,
      createRibbon,
      (renderer, dt) => {
        let low = 0
        if (active.current) {
          engine.spectrum.getByteFrequencyData(bins)
          for (let i = 1; i < bins.length; i++) low += bins[i] / (255 * (bins.length - 1))
        }
        level += (low - level) * (1 - Math.exp(-dt * 8))
        speed += ((active.current ? 0.52 : 0.18) - speed) * (1 - Math.exp(-dt * 4))
        phase += dt * (speed + 0.19 * level)
        renderer.draw(phase, level)
      },
      motion,
      1.0,
      eco,
    )
  }, [motion, engine, eco])
  return <canvas aria-hidden className="wave" ref={ref} />
}
export function Spectrum({ engine, playing = true }) {
  const ref = useRef()
  useEffect(() => {
    const canvas = ref.current,
      ctx = canvas.getContext('2d')
    const data = new Uint8Array(engine.spectrum.frequencyBinCount)
    let id
    let last = 0
    function draw(t = 0) {
      if (t && t - last < 33) {
        id = requestAnimationFrame(draw)
        return
      }
      last = t
      engine.spectrum.getByteFrequencyData(data)
      ctx.clearRect(0, 0, 800, 106)
      ctx.fillStyle = '#eee'
      for (let i = 0; i < 100; i++) {
        const height = data[Math.floor(2 ** (i / 13))] * 0.39 + 2
        ctx.fillRect(i * 8, 106 - height, 5, height)
      }
      if (playing) id = requestAnimationFrame(draw)
    }
    draw()
    return () => cancelAnimationFrame(id)
  }, [engine, playing])
  return <canvas className="spectrum" width="800" height="106" ref={ref} />
}
