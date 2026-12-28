const t = window.__TAURI__
const label = document.querySelector('div')
const close = document.querySelector('button')
t.event.listen('caption', ({ payload }) => {
  if (typeof payload !== 'string') return
  let text = payload,
    start = 0,
    width = 0,
    english = false
  if (payload.startsWith('~ncl1~')) {
    try {
      const parts = JSON.parse(payload.slice(6))
      if (Array.isArray(parts) && typeof parts[0] === 'string') [text, start, width, english] = parts
    } catch {}
  }
  document.documentElement.lang = english ? 'en' : 'ru'
  close.title = english ? 'Close' : 'Закрыть'
  close.setAttribute('aria-label', close.title)
  if (
    !Number.isSafeInteger(start) ||
    !Number.isSafeInteger(width) ||
    start < 0 ||
    width <= 0 ||
    start + width > text.length
  ) {
    label.textContent = text
    return
  }
  const active = document.createElement('mark')
  active.textContent = text.slice(start, start + width)
  label.replaceChildren(text.slice(0, start), active, text.slice(start + width))
})
document.querySelector('button').onclick = () => t.core.invoke('close_overlay')
document.body.onmousedown = (e) => {
  if (!e.target.closest('button')) t.window.getCurrentWindow().startDragging()
}
