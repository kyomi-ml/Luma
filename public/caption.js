const t = window.__TAURI__
t.event.listen('caption', (event) => (document.querySelector('div').textContent = event.payload))
document.querySelector('button').onclick = () => t.core.invoke('close_overlay')
document.body.onmousedown = (e) => {
  if (!e.target.closest('button')) t.window.getCurrentWindow().startDragging()
}
