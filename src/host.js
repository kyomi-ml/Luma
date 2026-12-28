import { tr, trStatus } from './uiText.mjs'
import { changeWindow, windowSuspended } from './windowMotion.js'

const host = window.__TAURI__
const subscribers = new Set()
if (host) {
  const invoke = (name, ...args) =>
    host.core.invoke('music', { name, args }).catch((e) => {
      throw new Error(trStatus(e instanceof Error ? e.message : String(e)))
    })
  // The service may fail before the first profile opens. Its supervisor will
  // replace this endpoint on service-ready, including after a manual retry.
  let ready = invoke('init').then(
    (base) => {
      window.musicBase = base
      return base
    },
    () => null,
  )
  async function endpoint() {
    const base = await ready
    if (!base) throw Error(tr('Фоновая служба недоступна. Повторите действие после восстановления.'))
    return base
  }
  let visibilityKnown = false
  const listening = host.event.listen('music', ({ payload }) => {
    if (payload.event === 'window-suspended') {
      visibilityKnown = true
      windowSuspended(payload.data)
    }
    if (payload.event === 'service-ready') {
      window.musicBase = payload.data.base
      ready = Promise.resolve(payload.data.base)
    }
    for (const cb of subscribers) cb(payload.event, payload.data)
  })
  // Reloading a profile preserves the native window. A hidden WebView can
  // report document.visibilityState === 'visible' until it is shown again.
  Promise.resolve(listening).then(async () => {
    if (visibilityKnown) return
    const current = host.window?.getCurrentWindow()
    if (!current?.isVisible || !current?.isMinimized) return
    const [visible, minimized] = await Promise.all([current.isVisible(), current.isMinimized()])
    if (visibilityKnown || (visible && !minimized)) return
    windowSuspended(true)
    for (const cb of subscribers) cb('window-suspended', true)
  }).catch(() => {})
  let epoch
  window.music = {
    async call(name, ...args) {
      if (name === 'window' && ['min', 'max', 'toggleFullscreen', 'fullscreen', 'exitFullscreen'].includes(args[0]))
        return changeWindow(invoke, args[0])
      if (name === 'exportReplay') return host.core.invoke('export_replay', args[0])
      if (name === 'copyReplay') return host.core.invoke('copy_replay', args[0])
      if (name === 'pcm') {
        if (!/^[0-9a-f-]{36}$/.test(args[0])) throw Error(tr('Вывод отключён'))
        const response = await fetch((await endpoint()) + 'pcm/' + args[0], {
          method: 'POST',
          body: args.at(-1),
          signal: AbortSignal.timeout(1500),
        })
        return response.ok
      }
      if (name === 'cloud') return invoke(name, { epoch, request: args[0] })
      if (name === 'catalogPreview' || name === 'upload') return invoke(name, args[0], args[1], epoch)
      if (name.startsWith('backup')) return invoke(name, { epoch, id: args[0] })
      if (name === 'searchLocal' || name === 'listenSummary' || name.startsWith('library')) return invoke(name, { ...args[0], epoch })
      if (name === 'pick') return invoke(name, args[0], epoch)
      if (['playlistImport', 'playlistExport', 'exportClip', 'exportTagged'].includes(name))
        return invoke(name, { epoch, value: args[0] })
      if (name === 'fileUrl') return (await endpoint()) + 'files/' + args[0]
      if (['storageWrite', 'chooseLocal', 'deferImport', 'importSelected'].includes(name))
        return invoke(name, { epoch, value: args[0] })
      const reply = await invoke(name, ...args)
      if (name === 'profileOpen' && reply?.epoch) epoch = reply.epoch
      return reply
    },
    events(cb) {
      subscribers.add(cb)
      return () => subscribers.delete(cb)
    },
  }
  document.addEventListener('mousedown', (e) => {
    if (
      e.button ||
      !e.target.closest('.bar') ||
      e.target.closest('button,input,select,.search,a,.windowBtns')
    )
      return
    if (e.detail === 2) window.music.call('window', 'max')
    else host.window.getCurrentWindow().startDragging()
  })
}
export function coverUrl(url) {
  return url?.startsWith('nm://app/files/') ? window.musicBase + url.slice(9) : url
}
