import { useEffect, useRef, useState } from 'react'
import { call } from './player'
import { automaticUpdates, releaseRepo } from './events'
import { Button, Switch } from './panels'
import { tr, trStatus, uiLocale } from './uiText.mjs'
import { bounded, retryWait } from './transportPlan.mjs'

const errors = {
  unsupported: 'Обновление в плеере доступно после установки через MSI.',
  busy: 'Служба обновлений занята. Повторите попытку.',
  version: 'Версия изменилась. Проверьте обновления ещё раз.',
  network: 'Не удалось скачать обновление. Проверьте соединение и повторите попытку.',
  rateLimited: 'Сервис GitHub временно ограничил запросы. Проверьте обновления позже.',
  metadata: 'Не удалось подтвердить версию установщика.',
  integrity: 'Проверка SHA-256 не пройдена. Установка отменена.',
  storage: 'Не удалось записать MSI. Проверьте свободное место.',
  cleanup: 'Не удалось удалить MSI. Закройте файл и повторите удаление.',
  handoff: 'Не удалось установить обновление. Закройте другие окна плеера и повторите попытку.',
  previous: 'Обновление не завершилось. Прежняя версия осталась на компьютере.',
  cancelledPrevious: 'Установка отменена. Прежняя версия осталась на компьютере.',
  installer: 'Не удалось проверить, какая версия осталась после установки.',
  installCancelled: 'Установка отменена. Прежнюю версию не удалось проверить.',
  reboot: 'Чтобы завершить обновление, перезагрузите компьютер.',
  // Older helpers also used "restart" for a failed player launch.
  restart: 'Перезапуск после обновления не подтверждён. Если Windows запросила перезагрузку, перезагрузите компьютер.',
}
const needsRepair = (error) => error === 'installer' || error === 'installCancelled'
const repairHint = 'Закройте плеер, откройте MSI установленной версии и выберите «Восстановить».'
const busy = (phase) => ['checking', 'downloading', 'verifying'].includes(phase)

// Only status reads are idempotent. Never replay a download, cancellation or
// installation when the IPC acknowledgement is lost. A new action or a
// detached profile cancels both the timeout and the next retry.
async function readStatus(signal, args) {
  for (const delay of [500, 1400, null]) {
    try {
      return await bounded(signal, () => call('updateStatus', ...args), 5000)
    } catch (error) {
      if (signal.aborted || delay == null) throw error
      await retryWait(signal, delay)
    }
  }
}

// The player owns the download across page changes. The host owns the verified MSI.
export function useUpdates(settings, notice, closePlayer) {
  const [status, set] = useState(null)
  const [release, show] = useState(null)
  const [checking, pending] = useState(false)
  const [error, fail] = useState('')
  const [unread, setUnread] = useState(null)
  const generation = useRef(0)
  const profile = useRef(null)
  const reading = useRef(null)
  const locked = useRef(false)
  const installing = useRef(false)
  const cancelled = useRef(false)
  const current = useRef()
  const enabled = automaticUpdates(settings)
  const auto = enabled && settings.autoInstall === true && status?.supported
  current.current = { enabled, auto, status, notice, unread }

  async function run(name, ...args) {
    if (!profile.current) return
    if (name === 'updateCancel') cancelled.current = true
    if (name === 'updateDownload') cancelled.current = false
    const id = ++generation.current
    reading.current?.abort()
    const request = name === 'updateStatus' ? new AbortController() : null
    reading.current = request
    setUnread(null)
    fail('')
    try {
      const result = request ? await readStatus(request.signal, args) : await call(name, ...args)
      if (id !== generation.current) return
      set(result || { supported: false, phase: 'idle' })
      if (result?.phase === 'ready') current.current.notice(tr('Обновление готово') + ' · ' + result.version)
      if (result?.phase === 'updated') current.current.notice(tr('Установлена версия ') + result.version)
      if (result?.error) current.current.notice(tr(errors[result.error] || errors.busy))
      return result
    } catch {
      if (id !== generation.current) return
      fail(errors.busy)
      if (request || busy(current.current.status?.phase)) setUnread(request ? args : [])
    } finally {
      if (reading.current === request) reading.current = null
    }
  }
  useEffect(() => {
    // This hook mounts only after the profile and library have opened and
    // React has committed the player. The native host checks the same gate.
    profile.current = {}
    run('updateStatus', 'profileReady')
    return () => {
      profile.current = null
      generation.current++
      reading.current?.abort()
    }
  }, [])
  useEffect(() => {
    if (!busy(status?.phase)) return
    const timer = setTimeout(() => {
      if (!installing.current) run('updateStatus')
    }, 500)
    return () => clearTimeout(timer)
  }, [status])
  async function check(background = false) {
    const owner = profile.current
    if (!owner || !current.current.status || current.current.unread) return
    const phase = current.current.status?.phase
    if (locked.current || busy(phase) || phase === 'ready' || phase === 'cleanup' || phase === 'installing') return
    locked.current = true
    pending(true)
    fail('')
    show(null)
    try {
      const result = await call('checkVersion')
      if (profile.current !== owner || (background && !current.current.enabled)) return
      show(result)
      if (!result?.update) return
      if (background) {
        current.current.notice(tr('Доступна версия ') + result.latest + tr(' · Настройки → Хранилище'))
      }
      if (current.current.auto && result.sha256) await run('updateDownload', result.latest)
    } catch (e) {
      if (profile.current === owner) fail(e.message)
    } finally {
      locked.current = false
      if (profile.current === owner) pending(false)
    }
  }
  const automatic = enabled && !!status
  useEffect(() => {
    if (!automatic) return
    const timer = setInterval(() => check(true), 86400000)
    const start = setTimeout(() => {
      // Keep the failure visible after a failed installation instead of creating a retry loop.
      if (current.current.status?.phase !== 'error') check(true)
    }, 4000)
    return () => {
      clearInterval(timer)
      clearTimeout(start)
    }
  }, [automatic, settings.autoInstall])

  async function install(restart, version) {
    if ((!restart && cancelled.current) || installing.current || !profile.current) return false
    installing.current = true
    try {
      const result = await run('updateInstall', version, restart)
      return result?.phase === 'installing'
    } finally {
      installing.current = false
    }
  }
  async function installOnExit() {
    // The host can finish verification while the player is saving its queue,
    // before the next status poll. Never wait for an unfinished download.
    const latest = await call('updateStatus').catch(() => null)
    if (cancelled.current || !current.current.auto || latest?.phase !== 'ready') return true
    return install(false, latest.version)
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
    retryStatus: unread ? () => run('updateStatus', ...unread) : null,
    onExit: auto ? installOnExit : null,
    install: () => closePlayer(() => install(true, status.version)),
    download: () => run('updateDownload', release.latest),
    cancel: () => run('updateCancel'),
  }
}

export function RecoveryAfterUpdate() {
  const [status,set]=useState(null)
  const [failed,warn]=useState(false)
  const english=uiLocale()==='en-US'
  useEffect(()=>{
    const request = new AbortController()
    readStatus(request.signal, ['recovery']).then(result=>{
      if(!request.signal.aborted) set(result)
    }).catch(()=>{})
    return () => request.abort()
  },[])
  if(status?.phase === 'error' && ['previous', 'cancelledPrevious', 'installer', 'installCancelled', 'restart', 'reboot'].includes(status.error)) {
    return <section>
      <p>{tr(errors[status.error])}</p>
      {needsRepair(status.error) && <p>{tr(repairHint)}</p>}
    </section>
  }
  if(status?.phase!=='confirming' || !status.version) return null
  const { version } = status
  return <section>
    <p>{english
      ? 'Installed '+version+'. The profile has not opened yet. Back up your profile before trying a repair. Open the same MSI and select Repair to replace program files only.'
      : 'Установлена версия '+version+'. Профиль пока не открылся. Сначала сохраните копию профиля. Чтобы восстановить файлы программы, откройте MSI этой же версии и выберите «Восстановить».'}</p>
    <Button onClick={async ()=>{
      warn(false)
      try { await call('open','releases',version) } catch { warn(true) }
    }}>{english?'Open release on GitHub':'Открыть выпуск на GitHub'}</Button>
    {failed && <p role="status">{tr('Не удалось открыть браузер')}</p>}
  </section>
}

export function ReleaseUpdates({ updates, change }) {
  const { status, release, checking, error, enabled, auto, open, check, download, cancel, install, retryStatus } = updates
  const phase = status?.phase
  const working = busy(phase)
  const ready = phase === 'ready'
  const cleanup = phase === 'cleanup'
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
      {status && (native || !status.error) && <p>{tr(native ? 'Новые версии скачиваются с GitHub. Перед установкой плеер сверит SHA-256 и сохранит вашу очередь.' : errors.unsupported)}</p>}
      <div className="hrow actions">
        {retryStatus
          ? <Button onClick={retryStatus}>{tr('Повторить')}</Button>
          : <Button onClick={() => check()} disabled={!status || checking || working || ready || cleanup || phase === 'installing'}>{tr('Проверить обновления')}</Button>}
        <Button onClick={() => open('releases')}>{tr('Релиз на GitHub')}</Button>
      </div>
      {(error || status?.error) && <p role="alert">{trStatus(error || errors[status.error] || errors.busy)}</p>}
      {needsRepair(status?.error) && <p>{tr(repairHint)}</p>}
      <div role="status" aria-live="polite">
        {checking && <p>{tr('Проверяю обновления…')}</p>}
        {phase === 'updated' && !release && <p>{tr('Установлена версия ')}{status.version}</p>}
        {phase === 'updated' && status.restartFailed &&
          <p>{tr('После установки плеер не смог запуститься автоматически.')}</p>}
        {phase === 'updated' && status.profileVerified &&
          <p>{uiLocale()==='en-US'?'Your profile and library opened successfully.':'Профиль и медиатека открылись успешно.'}</p>}
        {phase === 'cancelled' && !checking && <p>{tr('Загрузка отменена')}</p>}
        {release && !working && !ready && !checking && phase !== 'installing' && (
          <p>{release.update ? tr('Доступна версия ') + release.latest : tr('Новых версий не найдено')}</p>
        )}
        {working && !retryStatus && (
          <p>{phase === 'checking' ? tr('Проверяю установщик…') : phase === 'verifying' ? tr('Проверяю SHA-256…') : tr('Загрузка MSI · ') + progress + ' %'}</p>
        )}
        {ready && <p>{tr('Обновление готово')} · {status.version} · {tr('SHA-256 совпадает')}</p>}
        {phase === 'installing' && <p>{tr('Устанавливаю обновление…')}</p>}
      </div>
      {phase === 'downloading' && !retryStatus && <progress aria-label={tr('Загрузка MSI')} value={progress} max="100" />}
      <div className="hrow actions">
        {ready && <Button primary onClick={install}>{tr('Установить и перезапустить')}</Button>}
        {(working || ready || cleanup) && <Button onClick={cancel}>{tr(ready || cleanup ? 'Удалить загрузку' : 'Отменить загрузку')}</Button>}
        {release?.sha256 && !working && !ready && !cleanup && phase !== 'installing' && (!native || release.update) && (
          <>
            <Button primary onClick={native ? download : () => open('msi')}>{tr(native ? 'Скачать обновление' : 'Скачать MSI x64')}</Button>
            <span>Luma {release.latest} · {Math.ceil(release.size / 1048576)}{tr(' МБ')}</span>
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
