import { useState, useLayoutEffect, useEffect, useMemo, useRef } from 'react'
import { call } from './player'
import { mediaState } from './mediaState.mjs'
import { uiLocale } from './uiText.mjs'

// Do not send track IDs, local paths or private titles to the shell. A menu
// item carries a one-use ticket for this exact playback occurrence and state.
export function useTrayStatus({ p, settings, silver, liked, like, profile }) {
  const hidden = !!(settings.privateMode || p.privateTrack)
  const raw = p.activeRaw
  const matching = !!raw?.id && p.active?.id === raw.id
  const canLike = matching && !hidden && !p.loading && !raw.unavailable
  const { canNext } = mediaState(p, settings)
  const favorite = canLike && liked(raw)
  const [change, setChange] = useState(null)
  const operation = change?.id === raw?.id ? change : null
  const state = p.loading ? 'loading' : p.playing ? 'playing' : matching ? 'paused' : 'idle'
  const title = useMemo(
    () =>
      matching && !hidden
        ? Array.from([p.active.title, p.active.artist].filter(Boolean).join(' — ')).slice(0, 128).join('')
        : '',
    [matching, hidden, p.active?.title, p.active?.artist],
  )
  const ticket = useMemo(
    () => (canLike && !operation?.pending ? crypto.randomUUID() : ''),
    [canLike, favorite, operation, profile.epoch, p.playId, p.index, raw?.id, raw?.file],
  )
  const action = useRef(null)
  const consumed = useRef(null)
  const version = useRef(0)
  const english = useRef(false)
  const palette = useRef(silver)
  useLayoutEffect(() => {
    english.current = settings.language === 'en'
    palette.current = silver
    action.current = ticket ? { id: raw.id, ticket, run: () => like(raw), current: p.watchSelection() } : null
  })
  useLayoutEffect(() => {
    const epoch = profile.epoch
    // On a failed checkpoint the profile UI unmounts and the native tray
    // stays alive while the user resolves the storage problem.
    return () => {
      action.current = null
      call('trayUpdate', {
        epoch,
        revision: ++version.current,
        en: english.current,
        silver: palette.current,
        state: 'idle',
        hidden: true,
        title: '',
        ticket: '',
        favorite: false,
        hasQueue: false,
        hasNext: false,
      }).catch(() => {})
    }
  }, [profile.epoch])
  useEffect(
    () =>
      window.music.events((event, key) => {
        if (event !== 'tray-like') return
        const target = action.current
        if (!target || consumed.current === key || target.ticket !== key || !target.current()) return
        consumed.current = key
        action.current = null
        // The favorite state changes optimistically. Don't expose an inverse
        // action while the write is still pending. Reissue a fresh ticket on
        // resolution even if the request was refused or immediately reverted.
        const job = { id: target.id, pending: true }
        setChange(job)
        const finished = () => setChange((active) => (active === job ? { ...job, pending: false } : active))
        Promise.resolve(target.run()).then(finished, finished)
      }),
    [],
  )
  useLayoutEffect(() => {
    call('trayUpdate', {
      epoch: profile.epoch,
      revision: ++version.current,
      en: settings.language === 'en',
      silver,
      hidden,
      state,
      title,
      ticket,
      favorite,
      hasQueue: p.queue.length > 0,
      hasNext: canNext,
    }).catch(() => {})
  }, [
    profile.epoch,
    settings.language,
    silver,
    state,
    title,
    ticket,
    favorite,
    hidden,
    p.queue.length,
    canNext,
  ])
}

const labels = {
  startup: ['Открывать при входе в Windows', 'Open at Windows sign-in'],
  tray: ['Запускать в трее', 'Start in the system tray'],
  note: [
    'Настройки действуют на этом компьютере для текущего пользователя Windows.',
    'These settings apply to the current Windows user on this computer.',
  ],
  unavailable: [
    'Значок трея недоступен. При запуске откроется окно.',
    'The system tray is unavailable. The window will open on launch.',
  ],
  conflict: [
    'Эта запись автозапуска уже занята. Измените её в настройках Windows.',
    'Another Windows startup entry already uses this name. Review it in Windows settings.',
  ],
  unsupported: [
    'Для автозапуска установите Luma из MSI.',
    'Install Luma from the MSI to enable startup.',
  ],
  failed: [
    'Не удалось изменить параметры запуска. Проверьте доступ и повторите.',
    'Could not update startup settings. Check your permissions and try again.',
  ],
  retry: ['Повторить', 'Retry'],
}
const label = (key) => labels[key][uiLocale() === 'en-US' ? 1 : 0]

export function StartupSettings() {
  const [values, set] = useState(null)
  const [error, warn] = useState(false)
  const [busy, working] = useState(false)
  const lock = useRef(false)
  async function update(key, value) {
    if (lock.current) return
    lock.current = true
    warn(false)
    working(true)
    try {
      const latest = key ? await call('startupSet', { key, value }) : await call('startupStatus')
      if (latest && typeof latest.enabled === 'boolean') set(latest)
      else if (key) warn(true)
    } catch {
      warn(true)
    } finally {
      lock.current = false
      working(false)
    }
  }
  useEffect(() => {
    update()
  }, [])
  const row = (key, name, disabled) => (
    <label className="field">
      {label(name)}
      <input
        role="switch"
        type="checkbox"
        checked={!!values[key]}
        disabled={busy || disabled}
        onChange={(event) => update(key, event.target.checked)}
      />
    </label>
  )
  return (
    <>
      {values && (
        <>
          {row('enabled', 'startup', (!values.supported && !values.enabled) || values.conflict)}
          {row('hidden', 'tray', !values.tray && !values.hidden)}
          <p>
            {label(
              values.conflict
                ? 'conflict'
                : !values.supported
                  ? 'unsupported'
                  : !values.tray
                    ? 'unavailable'
                    : 'note',
            )}
          </p>
        </>
      )}
      {error && (
        <p role="alert">
          {label('failed')}{' '}
          <button className="link" disabled={busy} onClick={() => update()}>
            {label('retry')}
          </button>
        </p>
      )}
    </>
  )
}
