import { useEffect, useRef, useState } from 'react'
import { proceduralCanvases } from './components/liquid-glass/dom-snapshot'
import { createFrames } from './graphicsFrames'

// Intersection covers scrolled sections. Visibility covers minimization.
// During native zoom the compositor stretches the last complete frame.
function observeVisibility(canvas, change) {
  let onScreen = false,
    previous
  function sync() {
    const visible = onScreen && !document.hidden && !document.documentElement.hasAttribute('data-window-zoom')
    if (visible === previous) return
    previous = visible
    change(visible)
  }
  const view = new IntersectionObserver(([entry]) => {
    onScreen = entry.isIntersecting
    sync()
  })
  view.observe(canvas)
  document.addEventListener('visibilitychange', sync)
  window.addEventListener('window-zoom-start', sync)
  window.addEventListener('window-zoom-end', sync)
  return () => {
    view.disconnect()
    document.removeEventListener('visibilitychange', sync)
    window.removeEventListener('window-zoom-start', sync)
    window.removeEventListener('window-zoom-end', sync)
  }
}

function createWorker(canvas, kind, notify, fallback) {
  let worker,
    initial = {}
  try {
    worker = new Worker(new URL('./graphics.worker.js', import.meta.url), { type: 'module' })
    worker.onmessage = ({ data }) => {
      if (data === 'unavailable') return fallback()
      if (data === 'ready' && initial) {
        worker.postMessage(initial)
        initial = null
      }
      notify(data)
    }
    worker.onerror = (error) => {
      error.preventDefault()
      fallback()
    }
    const surface = canvas.transferControlToOffscreen()
    worker.postMessage({ canvas: surface, kind }, [surface])
    return {
      // Do not queue old pointer or resize events during cold GPU startup.
      update(message) {
        if (initial) Object.assign(initial, message)
        else worker.postMessage(message)
      },
      dispose() {
        worker.onmessage = worker.onerror = null
        worker.terminate()
      },
    }
  } catch {
    worker?.terminate()
    fallback()
    return null
  }
}

function mount(canvas, kind, local, fallback) {
  let scene,
    visible,
    width = 0,
    height = 0,
    engine,
    playing,
    motion,
    eco
  const fabric = kind === 'fabric'
  let haze = 32
  const meter = kind === 'spectrum'
  const bins = new Uint8Array(meter ? 256 : 12)
  const shell = canvas.closest('.shell')
  const panel = (selector) => {
    const box = shell?.querySelector(selector)?.getBoundingClientRect()
    const rail = selector === 'aside'
    if (!box?.width || !box.height || (rail && getComputedStyle(shell, '::before').display === 'none'))
      return [-100, -100, 0, 0]
    // The pane spans the title bar and the list. Refracting just the list
    // leaves a second bright rim behind the first navigation item.
    const top = rail ? shell.querySelector('.bar')?.getBoundingClientRect().top ?? box.top : box.top
    const half = (box.bottom - top) / 2
    return [box.left + box.width / 2, height - top - half, box.width / 2, half]
  }
  function notify(event) {
    if (event === 'sample') {
      if (!playing || !motion || !visible) return scene.update({ bins: null })
      engine.spectrum.getByteFrequencyData(bins)
      scene.update({ bins })
      return
    }
    if (event === 'painted') {
      if (!meter) proceduralCanvases.add(canvas)
      canvas.style.visibility = ''
    } else {
      proceduralCanvases.delete(canvas)
      canvas.hidden = event !== 'ready'
      // The surface is transparent or black until its first complete frame.
      canvas.style.visibility = canvas.hidden ? '' : 'hidden'
    }
    // Let Liquid Glass wait for the GPU without creating another WebGL context
    // on the main thread while the browser is still starting its GPU process.
    if (fabric) canvas.toggleAttribute('data-pane-ready', event === 'painted')
    if (fabric && (event === 'painted' || event === 'unavailable')) {
      canvas.dispatchEvent(new Event('fabric-ready', { bubbles: true }))
    }
  }
  // A worker can render many frames between two busy WebView frames.
  // Wait for a complete window frame without a new ResizeObserver entry
  // as well as a short quiet interval before committing a small resize.
  let resizeFrame = null,
    resizedAt
  function cancelResize() {
    if (resizeFrame !== null) cancelAnimationFrame(resizeFrame)
    resizeFrame = null
  }
  function settleResize() {
    if (performance.now() - resizedAt < 70) {
      resizeFrame = requestAnimationFrame(settleResize)
      return
    }
    resizeFrame = null
    scene?.update({ resizing: false })
  }
  function sync() {
    if (!visible || !width || !height || !canvas.isConnected) {
      cancelResize()
      scene?.update({ visible: false })
      return
    }
    if (!scene) {
      canvas.style.visibility = 'hidden'
      if (!local && typeof Worker !== 'undefined' && canvas.transferControlToOffscreen) {
        scene = createWorker(canvas, kind, notify, fallback)
      } else {
        scene = createFrames(canvas, kind, notify)
      }
    }
    if (meter) motion = !shell?.hasAttribute('data-still')
    if (!fabric && shell) eco = shell.hasAttribute('data-eco')
    const layout = { width, height }
    if (fabric) {
      layout.rail = panel('aside')
      layout.haze = haze
      layout.dock = panel('footer')
    }
    scene?.update({ visible: true, motion, eco, playing, layout, resizing: resizeFrame !== null })
  }
  // Pointer input for controls remains synchronous. Only the decorative
  // surface needs the latest sample per frame, even on a high-polling mouse.
  let wakeFrame, pointerX, pointerY
  function flushWake() {
    wakeFrame = undefined
    if (visible && motion && scene) {
      if (pointerX !== undefined && width && height)
        scene.update({ x: pointerX / width, y: 1 - pointerY / height })
      else if (eco) scene.update({ wake: true })
    }
    pointerX = undefined
  }
  function wake(e) {
    if (!visible || !motion || !scene) return
    if (fabric && e.type === 'pointermove' && width && height) {
      pointerX = e.clientX
      pointerY = e.clientY
    } else if (!eco) return
    wakeFrame ??= requestAnimationFrame(flushWake)
  }
  const size = new ResizeObserver((entries) => {
    const entry = entries.find((item) => item.target === canvas)
    if (entry) {
      if (
        !meter &&
        visible &&
        scene &&
        width &&
        height &&
        (width !== entry.contentRect.width || height !== entry.contentRect.height)
      ) {
        cancelResize()
        resizedAt = performance.now()
        resizeFrame = requestAnimationFrame(() => {
          resizeFrame = requestAnimationFrame(settleResize)
        })
      }
      width = entry.contentRect.width
      height = entry.contentRect.height
    }
    sync()
  })
  size.observe(canvas)
  // The compact rail and Settings replace each other without resizing the
  // WebView. The title's width follows the rail even when its DOM node changes.
  if (fabric && shell) {
    for (const anchor of shell.querySelectorAll('.bar .brand, footer.panel')) size.observe(anchor)
  }
  const stop = observeVisibility(canvas, (value) => {
    visible = value
    sync()
  })
  const observer = !fabric && shell ? new MutationObserver(sync) : null
  if (observer) observer.observe(shell, { attributes: true, attributeFilter: ['data-still', 'data-eco'] })
  if (!meter) {
    window.addEventListener('pointermove', wake, { passive: true })
    window.addEventListener('keydown', wake)
  }
  return {
    configure(opts) {
      if (fabric) haze = opts.haze
      playing = opts.playing
      motion = opts.motion
      eco = opts.eco
      engine = opts.engine
      sync()
    },
    dispose() {
      stop()
      cancelAnimationFrame(wakeFrame)
      cancelResize()
      size.disconnect()
      observer?.disconnect()
      window.removeEventListener('pointermove', wake)
      window.removeEventListener('keydown', wake)
      proceduralCanvases.delete(canvas)
      scene?.dispose()
    },
  }
}

function Scene({ kind, playing, motion, eco, engine, haze }) {
  const ref = useRef(),
    controller = useRef()
  // A transferred canvas cannot be reused when the host blocks the worker.
  const [local, fallback] = useState(false)
  useEffect(() => {
    controller.current = mount(ref.current, kind, local, () => fallback(true))
    return () => controller.current.dispose()
  }, [kind, local])
  useEffect(() => {
    controller.current.configure({ playing, motion, eco, engine, haze })
  }, [kind, local, playing, motion, eco, engine, haze])
  const meter = kind === 'spectrum'
  return (
    <canvas
      key={String(local)}
      aria-hidden
      className={kind === 'fabric' ? undefined : kind}
      ref={ref}
      width={meter ? 800 : undefined}
      height={meter ? 106 : undefined}
    />
  )
}
export function Fabric({ motion, eco, haze = 32 }) {
  return <div className="fabric">{motion && <Scene kind="fabric" motion eco={eco} haze={haze} />}</div>
}
export function Wave(props) {
  return <Scene kind="wave" {...props} />
}
export function Spectrum({ engine, playing = true }) {
  return <Scene kind="spectrum" engine={engine} playing={playing} />
}
