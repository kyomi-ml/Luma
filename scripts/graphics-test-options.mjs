// Hosted Windows runners have no hardware adapter. Use Chromium's software
// GLES driver only in these isolated, local-fixture tests. Normal Chrome and
// the packaged WebView2 keep their own graphics configuration.
export const graphicsTestArgs = [
  '--mute-audio',
  '--disable-background-networking',
  ...(process.env.GITHUB_ACTIONS === 'true' ? ['--use-gl=angle', '--use-angle=swiftshader'] : []),
]

// Pause only the test page's frame callbacks. Timers, CSS and worker
// canvases keep running, as they do while the renderer waits on a slow paint.
export function holdWindowFrames() {
  const request = window.requestAnimationFrame.bind(window)
  const cancel = window.cancelAnimationFrame.bind(window)
  const pending = new Map()
  let id = 0
  window.requestAnimationFrame = (cb) => {
    pending.set(--id, cb)
    return id
  }
  window.cancelAnimationFrame = (id) => (id < 0 ? pending.delete(id) : cancel(id))
  window.testFrames = {
    async tick() {
      const now = await new Promise(request)
      const current = [...pending.keys()]
      for (const id of current) {
        const callback = pending.get(id)
        pending.delete(id)
        callback?.(now)
      }
    },
    restore() {
      window.requestAnimationFrame = request
      window.cancelAnimationFrame = cancel
      for (const cb of pending.values()) request(cb)
      delete window.testFrames
    },
  }
}
