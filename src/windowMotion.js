// WebView2 can resize before or after the native command resolves.
// Anchor the first new frame to the previous on-screen content bounds.
let pending, animation
export function changeWindow(invoke, op) {
  const shell = document.querySelector('.shell')
  pending?.()
  if (!shell || shell.hasAttribute('data-still') || matchMedia('(prefers-reduced-motion: reduce)').matches) {
    animation?.cancel()
    return invoke('window', op)
  }
  const rect = shell.getBoundingClientRect()
  const x = window.screenX + rect.left, y = window.screenY + rect.top
  const w = innerWidth, h = innerHeight
  const timeout = setTimeout(clear, 600)
  function clear() {
    clearTimeout(timeout)
    window.removeEventListener('resize', zoom)
    if (pending === clear) pending = null
  }
  function zoom() {
    if (pending !== clear || (w === innerWidth && h === innerHeight)) return
    clear()
    animation?.cancel()
    if (!shell.isConnected || shell.hasAttribute('data-still') || !innerWidth || !innerHeight) return
    const sx = rect.width / innerWidth, sy = rect.height / innerHeight
    const dx = x - window.screenX + (rect.width - innerWidth) / 2
    const dy = y - window.screenY + (rect.height - innerHeight) / 2
    document.documentElement.dataset.windowZoom = ''
    animation = shell.animate([
      { transform: 'translate3d(' + dx + 'px, ' + dy + 'px, 0) scale(' + sx + ', ' + sy + ')' },
      { transform: 'translate3d(0,0,0) scale(1)' },
    ], { id: 'window-zoom', duration: 360, easing: 'cubic-bezier(.2,.8,.24,1)' })
    animation.onfinish = animation.oncancel = (e) => {
      if (e.target !== animation) return
      animation = null
      delete document.documentElement.dataset.windowZoom
      window.dispatchEvent(new Event('window-zoom-end'))
    }
  }
  pending = clear
  window.addEventListener('resize', zoom)
  return invoke('window', op).then(zoom, (error) => { clear(); throw error })
}
