import { tr, trStatus } from './uiText.mjs'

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
  host.event.listen('music', ({ payload }) => {
    if (payload.event === 'service-ready') {
      window.musicBase = payload.data.base
      ready = Promise.resolve(payload.data.base)
    }
    for (const cb of subscribers) cb(payload.event, payload.data)
  })
  let epoch
  window.music = {
    async call(name, ...args) {
      if (name === 'exportReplay') return host.core.invoke('export_replay', args[0])
      if (name === 'pcm' || (name === 'infer' && args[0] === 'split')) {
        const pcm = name === 'pcm'
        if (pcm && !/^[0-9a-f-]{36}$/.test(args[0])) throw Error(tr('Вывод отключён'))
        const response = await fetch((await endpoint()) + (pcm ? 'pcm/' + args[0] : 'split'), {
          method: 'POST',
          body: args.at(-1),
          signal: pcm ? AbortSignal.timeout(1500) : undefined,
        })
        if (pcm) return response.ok
        if (!response.ok) {
          const reason = {
            409: 'Дождитесь окончания другой обработки.',
            422: 'Модель не запустилась. Проверьте её в настройках хранилища.',
            503: 'Обработка остановлена. Повторите попытку.',
            504: 'Разделение заняло слишком много времени. Закройте другие программы и повторите.',
          }
          throw Error(tr(reason[response.status] || 'Не удалось обработать запись. Повторите попытку.'))
        }
        if (name === 'infer') return new Int16Array(await response.arrayBuffer())
        return
      }
      if (name === 'cloud') return invoke(name, { epoch, request: args[0] })
      if (name.startsWith('backup')) return invoke(name, { epoch, id: args[0] })
      if (name === 'searchLocal' || name.startsWith('library')) return invoke(name, { ...args[0], epoch })
      if (name === 'pick') return invoke(name, args[0], epoch)
      if (name === 'playlistImport' || name === 'playlistExport') return invoke(name, { epoch, value: args[0] })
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
      !e.target.closest('.bar,.mini footer') ||
      e.target.closest('button,input,select,.search,a,.windowBtns')
    )
      return
    if (e.detail === 2) invoke('window', e.target.closest('.mini') ? 'restore' : 'max')
    else host.window.getCurrentWindow().startDragging()
  })
}
export function coverUrl(url) {
  return url?.startsWith('nm://app/files/') ? window.musicBase + url.slice(9) : url
}
