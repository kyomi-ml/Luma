// Windows animates the actual window in DWM. Don't scale the WebView a second
// time. Hold the last glass frame until the WebView has presented its new size.
let frame,
  fallback,
  pending,
  suspended = false
const root = document.documentElement

function reset() {
  cancelAnimationFrame(frame)
  clearTimeout(fallback)
  frame = fallback = undefined
}

function suspend() {
  reset()
  if (root.hasAttribute('data-window-zoom')) return
  window.addEventListener('resize', afterPaint)
  root.dataset.windowZoom = ''
  window.dispatchEvent(new Event('window-zoom-start'))
}

function resume() {
  reset()
  if (pending || suspended || !root.hasAttribute('data-window-zoom')) return
  window.removeEventListener('resize', afterPaint)
  delete root.dataset.windowZoom
  window.dispatchEvent(new Event('window-zoom-end'))
}

function afterPaint() {
  if (pending || suspended || !root.hasAttribute('data-window-zoom')) return
  reset()
  // The host acknowledgement and the final resize can arrive in either order.
  // Wait for a paint at stable bounds. Background WebViews may suspend rAF.
  frame = requestAnimationFrame(() => {
    frame = requestAnimationFrame(resume)
  })
  fallback = setTimeout(resume, 240)
}

export function windowSuspended(value) {
  suspended = value
  if (value) suspend()
  else afterPaint()
}
export function windowHidden() {
  return suspended || document.hidden
}

export function changeWindow(invoke, op) {
  const animate =
    !document.querySelector('.shell[data-still]') && !matchMedia('(prefers-reduced-motion: reduce)').matches
  // Serialize only the native commands. Reversals needn't wait for an animation.
  const start = async () => invoke('window', op, animate)
  if (animate || op === 'min') suspend()
  const request = pending ? pending.then(start, start) : start()
  pending = request
  return request.finally(() => {
    if (pending !== request) return
    pending = null
    // A final no-op or failure may follow a real resize in this same queue.
    afterPaint()
  })
}
