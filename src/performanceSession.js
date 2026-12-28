import { useSyncExternalStore } from 'react'
import { coverQueue } from './coverQueue.mjs'
import { createTimeline, memorySummary, startup, startupSummary } from './performanceMeasure.mjs'
import { windowHidden } from './windowMotion'

// The recorder belongs to the current WebView, not the settings screen. Moving
// to the screen that stutters must not end the test. Nothing runs by default.
let state = { phase: 'idle' }
const listeners = new Set()
function publish(next) {
  state = next
  for (const listener of listeners) listener()
}
function subscribe(listener) {
  listeners.add(listener)
  return () => listeners.delete(listener)
}
export function usePerformanceSession() {
  return useSyncExternalStore(subscribe, () => state)
}
export function resetPerformanceSession() {
  state.dispose?.()
  publish({ phase: 'idle' })
}

export async function readMemory() {
  try {
    return memorySummary(await window.music.call('rendererMemory'))
  } catch {
    return memorySummary(null)
  }
}

function category(event) {
  if (event.type === 'wheel') return 'scroll'
  if (event.type === 'keydown') return 'keyboard'
  const node = event.target
  if (!(node instanceof Element)) return 'other'
  if (node.closest('.windowBtns, .bar .brand')) return 'window'
  if (node.closest('.waveSeek, .progress')) return 'seek'
  if (node.closest('select, .menu, summary, dialog')) return 'menu'
  if (node.closest('aside, nav')) return 'navigation'
  return 'other'
}

export function recordPerformance(reference) {
  if (state.phase !== 'idle') return
  const samples = createTimeline()
  const start = performance.now()
  const before = coverQueue.stats()
  const controller = new AbortController()
  const options = { signal: controller.signal, capture: true, passive: true }
  let frame
  function tick(now) {
    frame = null
    if (windowHidden()) return samples.suspend()
    samples.frame(now)
    frame = requestAnimationFrame(tick)
  }
  function visibility() {
    samples.suspend()
    cancelAnimationFrame(frame)
    if (!windowHidden()) frame = requestAnimationFrame(tick)
  }
  function input(event) {
    if (!windowHidden()) {
      const now = performance.now()
      samples.input(category(event), event.timeStamp, now)
    }
  }
  for (const type of ['pointerdown', 'keydown', 'wheel']) window.addEventListener(type, input, options)
  window.addEventListener('window-zoom-start', () => samples.action('window', performance.now()), options)
  document.addEventListener('visibilitychange', visibility, options)
  const detach = window.music?.events?.((name) => {
    if (name === 'window-suspended') visibility()
  })
  visibility()
  const timer = setTimeout(finish, 60000)
  function dispose() {
    clearTimeout(timer)
    controller.abort()
    detach?.()
    cancelAnimationFrame(frame)
  }
  window.addEventListener('pagehide', resetPerformanceSession, options)
  async function finish() {
    if (controller.signal.aborted) return
    dispose()
    const durationMs = Math.round(performance.now() - start)
    const covers = coverQueue.stats()
    for (const key of ['evictions', 'cancellations', 'failures']) covers[key] -= before[key]
    const results = samples.snapshot()
    const pending = { phase: 'finishing' }
    publish(pending)
    const memory = await readMemory()
    if (pending !== state) return
    // Only numeric fields and fixed action names. Never add raw event data,
    // error messages, filenames, profile information or application settings.
    const report = {
      version: 1, durationMs, ...results, covers, memory,
      startupMs: startup.snapshot(), referenceMs: startupSummary(reference),
    }
    publish({ phase: 'ready', report, discard: () => publish({ phase: 'idle' }) })
  }
  publish({ phase: 'recording', finish, dispose })
}
