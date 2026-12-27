import { useEffect, useRef, useState } from 'react'
import { call } from './player'
import { automaticUpdates, releaseRepo, sound } from './events'
import { Button, Switch } from './panels'
import { tr, trStatus } from './uiText.mjs'

const errors = {
  unsupported: 'Обновление в плеере доступно после установки через MSI.',
  busy: 'Служба обновлений занята. Повторите попытку.',
  version: 'Версия изменилась. Проверьте обновления ещё раз.',
  network: 'Не удалось скачать обновление. Проверьте соединение и повторите попытку.',
  metadata: 'Не удалось подтвердить версию установщика.',
  integrity: 'Проверка SHA-256 не пройдена. Установка отменена.',
  storage: 'Не удалось записать MSI. Проверьте свободное место.',
  installer: 'Не удалось установить обновление. Закройте другие окна плеера и повторите попытку.',
  restart: 'Чтобы завершить обновление, перезагрузите компьютер.',
}
const busy = (phase) => ['checking', 'downloading', 'verifying'].includes(phase)

// The player owns the download across page changes. The host owns the verified MSI.
export function useUpdates(settings, notice, closePlayer) {
  const [status, set] = useState(null)
  const [release, show] = useState(null)
  const [checking, pending] = useState(false)
  const [error, fail] = useState('')
  const generation = useRef(0)
  const locked = useRef(false)
  const current = useRef()
  const enabled = automaticUpdates(settings)
  const auto = enabled && settings.autoInstall === true && status?.supported
  current.current = { enabled, auto, status, notice }

  async function run(name, ...args) {
    const id = ++generation.current
    fail('')
    try {
      const result = await call(name, ...args)
      if (id !== generation.current) return
      set(result || { supported: false, phase: 'idle' })
      if (result?.phase === 'ready') current.current.notice(tr('Обновление готово') + ' · ' + result.version)
      if (result?.phase === 'updated') current.current.notice(tr('Установлена версия ') + result.version)
      if (result?.error) current.current.notice(tr(errors[result.error] || errors.busy))
      return result
    } catch {
      if (id === generation.current) fail(errors.busy)
    }
  }
  useEffect(() => {
    run('updateStatus')
    return () => { generation.current++ }
  }, [])
  useEffect(() => {
    if (!busy(status?.phase)) return
    const timer = setTimeout(() => run('updateStatus'), 500)
    return () => clearTimeout(timer)
  }, [status])
  async function check(background = false) {
    const phase = current.current.status?.phase
    if (locked.current || busy(phase) || phase === 'ready' || phase === 'installing') return
    locked.current = true
    pending(true)
    fail('')
    show(null)
    try {
      const result = await call('checkVersion')
      if (background && !current.current.enabled) return
      show(result)
      if (!result?.update) return
      if (background) {
        sound('update_ready')
        current.current.notice(tr('Доступна версия ') + result.latest + tr(' · Настройки → Хранилище'))
      }
      if (current.current.auto && result.sha256) await run('updateDownload', result.latest)
    } catch (e) {
      fail(e.message)
    } finally {
      locked.current = false
      pending(false)
    }
  }
  useEffect(() => {
    if (!enabled) return
    const timer = setInterval(() => check(true), 86400000)
    const start = setTimeout(() => {
      // Keep the failure visible after a failed installation instead of creating a retry loop.
      if (current.current.status?.phase !== 'error') check(true)
    }, 4000)
    return () => {
      clearInterval(timer)
      clearTimeout(start)
    }
  }, [enabled, settings.autoInstall])

  async function install(restart) {
    const result = await run('updateInstall', status.version, restart)
    return result?.phase === 'installing'
  }
  async function open(kind) {
    fail('')
    try {
      if (release?.sha256) await call('open', kind, release.latest)
      else await call('open', 'releases')
    } catch (e) {
      fail(e.message)
    }
  }
  return {
    status, release, checking, error, enabled, auto, open, check,
    onExit: auto && status?.phase === 'ready' ? () => install(false) : null,
    install: () => closePlayer(() => install(true)),
    download: () => run('updateDownload', release.latest),
    cancel: () => run('updateCancel'),
  }
}

export function ReleaseUpdates({ updates, change }) {
  const { status, release, checking, error, enabled, auto, open, check, download, cancel, install } = updates
  const phase = status?.phase
  const working = busy(phase)
  const ready = phase === 'ready'
  const native = status?.supported
  const hash = status?.sha256 || release?.sha256
  const progress = status?.total ? Math.floor(100 * status.received / status.total) : 0
  return (
    <>
      <h3>{tr('Обновления')}</h3>
      <Switch
        label={tr('Проверять обновления при запуске и раз в сутки')}
        value={enabled}
        onChange={(updates) => change({ updates, repo: releaseRepo, autoInstall: updates && !!auto })}
      />
      {native && (
        <Switch
          label={tr('Загружать автоматически и устанавливать при выходе')}
          value={!!auto}
          onChange={(autoInstall) => change({ autoInstall, updates: true, repo: releaseRepo })}
        />
      )}
      <p>{tr(native ? 'Новые версии скачиваются с GitHub. Перед установкой плеер сверит SHA-256 и сохранит вашу очередь.' : errors.unsupported)}</p>
      <div className="hrow actions">
        <Button onClick={() => check()} disabled={checking || working || ready || phase === 'installing'}>{tr('Проверить обновления')}</Button>
        <Button onClick={() => open('releases')}>{tr('Релиз на GitHub')}</Button>
      </div>
      {(error || status?.error) && <p role="alert">{trStatus(error || errors[status.error] || errors.busy)}</p>}
      <div role="status" aria-live="polite">
        {checking && <p>{tr('Проверяю обновления…')}</p>}
        {phase === 'updated' && !release && <p>{tr('Установлена версия ')}{status.version}</p>}
        {phase === 'cancelled' && !checking && <p>{tr('Загрузка отменена')}</p>}
        {release && !working && !ready && !checking && phase !== 'installing' && (
          <p>{release.update ? tr('Доступна версия ') + release.latest : tr('Новых версий не найдено')}</p>
        )}
        {working && (
          <p>{phase === 'checking' ? tr('Проверяю установщик…') : phase === 'verifying' ? tr('Проверяю SHA-256…') : tr('Загрузка MSI · ') + progress + ' %'}</p>
        )}
        {ready && <p>{tr('Обновление готово')} · {status.version} · {tr('SHA-256 совпадает')}</p>}
        {phase === 'installing' && <p>{tr('Устанавливаю обновление…')}</p>}
      </div>
      {phase === 'downloading' && <progress aria-label={tr('Загрузка MSI')} value={progress} max="100" />}
      <div className="hrow actions">
        {ready && <Button primary onClick={install}>{tr('Установить и перезапустить')}</Button>}
        {(working || ready) && <Button onClick={cancel}>{tr(ready ? 'Удалить загрузку' : 'Отменить загрузку')}</Button>}
        {release?.sha256 && !working && !ready && phase !== 'installing' && (!native || release.update) && (
          <>
            <Button primary onClick={native ? download : () => open('msi')}>{tr(native ? 'Скачать обновление' : 'Скачать MSI x64')}</Button>
            <span>noctlume {release.latest} · {Math.ceil(release.size / 1048576)}{tr(' МБ')}</span>
          </>
        )}
      </div>
      {ready && auto && <p>{tr('Обновление установится при выходе из плеера. Сворачивание в трей не завершает работу.')}</p>}
      {hash && (
        <label className="field">
          SHA-256
          <input className="filter grow" readOnly value={hash} onFocus={(e) => e.target.select()} />
        </label>
      )}
    </>
  )
}
