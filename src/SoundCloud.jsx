import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { ExternalLink, Link2, LoaderCircle, Search, X } from 'lucide-react'
import { Button, IconButton } from './panels'
import { Choice } from './Choice.jsx'
import { call } from './player'
import { tr } from './uiText.mjs'
import { soundCloudFrame, soundCloudLink, soundCloudQuery, soundCloudSessionMessage } from './soundcloud.mjs'
import { SoundCloudLinks } from './SoundCloudLinks.jsx'
import './soundcloud.css'

const errors = {
  invalid: 'Нужна публичная ссылка на трек или плейлист SoundCloud. Приватные ссылки не поддерживаются.',
  short: 'Не удалось раскрыть короткую ссылку. Скопируйте полный адрес трека или плейлиста из браузера.',
  busy: 'Слишком много запросов к SoundCloud. Попробуйте позже.',
  network: 'Нет ответа от SoundCloud. Проверьте подключение и повторите попытку.',
  unavailable: 'Для этой записи плеер недоступен. Автор мог ограничить встраивание.',
  browser: 'Не удалось открыть браузер',
}
export function SoundCloud({ draft, p, integration, settings, change, bookmarks, setBookmarks }) {
  const [value, setValue] = useState('')
  const [error, fail] = useState('')
  const [busy, setBusy] = useState(false)
  const [player, setPlayer] = useState(null)
  const [waiting, setWaiting] = useState(false)
  const [route, setRoute] = useState(null)
  const [category, selectCategory] = useState('soundcloudSearch')
  const [comments, showComments] = useState(false)
  const assistance = settings.soundCloudAssist !== false
  const session = useRef(null)
  const input = useRef(null)
  const restoreInput = useRef(false)
  const request = useRef(null)
  const state = useRef()
  const blocked = !!p.direct || integration.exclusive || integration.busy
  const link = soundCloudLink(value)
  const query = !link && soundCloudQuery(value)
  const running = p.playing || p.loading
  const active = player && !running && !blocked
  state.current = { blocked, p }

  function cancelRequest() {
    const ticket = request.current
    request.current = null
    if (ticket) call('soundcloudCancel', ticket).catch(() => {})
    if (session.current) call('soundcloudClose', session.current).catch(() => {})
    session.current = null
  }
  function stop() {
    cancelRequest()
    setBusy(false)
    setPlayer(null)
    setRoute(null)
    setWaiting(false)
  }
  function lost() {
    if (!request.current && !session.current) return
    // Keep the address in the field. Reopening a third-party player after
    // sleep or a service restart requires a fresh user action.
    stop()
    fail('expired')
  }
  function edit(value) {
    stop()
    setValue(value)
    fail('')
  }
  useLayoutEffect(() => {
    edit(draft?.text || '')
    if (draft?.error) fail('invalid')
    input.current?.focus({ preventScroll: true })
    window.addEventListener('player-starting', stop)
    const off = window.music.events((name) => {
      if (name === 'service-down') lost()
    })
    return () => {
      off()
      window.removeEventListener('player-starting', stop)
      cancelRequest()
    }
  }, [draft])
  useLayoutEffect(() => {
    if (blocked || (player && running)) stop()
  }, [blocked, player, running])
  useLayoutEffect(() => {
    if (!active && restoreInput.current) {
      restoreInput.current = false
      input.current?.focus({ preventScroll: true })
    }
  }, [active])
  useEffect(() => {
    if (!active) return
    const ticket = session.current
    let live = true
    let revision = 0
    const current = () => live && ticket === session.current
    const status = async () => {
      if (!current()) return
      const request = ++revision
      try {
        const next = await call('soundcloudStatus', ticket)
        if (!current() || request !== revision) return
        if (next === false) lost()
        else setRoute(next)
      } catch {
        if (current() && request === revision) setRoute({ available: false })
      }
    }
    const visible = () => {
      if (!document.hidden) status()
    }
    const off = window.music.events((name, suspended) => {
      if (name === 'service-ready' || (name === 'window-suspended' && !suspended)) status()
    })
    document.addEventListener('visibilitychange', visible)
    status()
    const timer = setInterval(status, 45000)
    return () => {
      live = false
      clearInterval(timer)
      document.removeEventListener('visibilitychange', visible)
      off()
    }
  }, [active, waiting])
  useEffect(() => {
    if (!active || typeof p.sleep !== 'number') return
    const id = setTimeout(stop, Math.max(0, p.sleep - Date.now()))
    return () => clearTimeout(id)
  }, [active, p.sleep])
  useEffect(() => {
    if (!waiting || !player) return
    const ticket = session.current
    const id = setTimeout(() => {
      if (!ticket || session.current !== ticket) return
      stop()
      fail('network')
    }, 14000)
    return () => clearTimeout(id)
  }, [waiting, player])

  async function openLink(target = link) {
    if (blocked || request.current) return
    if (!target) return fail('invalid')
    const ticket = crypto.randomUUID()
    request.current = ticket
    fail('')
    setBusy(true)
    setValue(target.url)
    try {
      const result = await call('soundcloud', target.url, ticket, assistance)
      if (request.current !== ticket || state.current.blocked) return
      const src = soundCloudFrame(result, comments)
      if (!src) return fail(Object.hasOwn(errors, result?.error) ? result.error : 'unavailable')
      // Preserve the main selection and its position. Nothing auto-plays on open,
      // back navigation, widget close or a failed metadata lookup.
      if (state.current.p.pauseForWidget() === false) return
      session.current = ticket
      setValue(result.url)
      setWaiting(true)
      setPlayer({ src, playlist: result.kind !== 'tracks' })
    } catch {
      if (request.current === ticket) fail('network')
    } finally {
      if (request.current === ticket) {
        if (session.current !== ticket) call('soundcloudClose', ticket).catch(() => {})
        request.current = null
        setBusy(false)
      }
    }
  }
  async function external(action, arg) {
    stop()
    fail('')
    try {
      await call('open', action, arg)
    } catch {
      fail('browser')
    }
  }
  return (
    <section className="scPanel" aria-label="SoundCloud">
      <div className="scHeader">
        <h2>SoundCloud</h2>
        {active && (
          <Button
            icon={X}
            onClick={() => {
              restoreInput.current = true
              stop()
            }}
          >
            {tr('Закрыть плеер')}
          </Button>
        )}
      </div>
      {!active ? (
        <form
          className="scForm"
          onSubmit={(event) => {
            event.preventDefault()
            if (query) external(category, query)
            else openLink()
          }}
        >
          <label className="scField">
            {query ? <Search size={17} /> : <Link2 size={17} />}
            <input
              ref={input}
              type="text"
              spellCheck={false}
              autoComplete="off"
              maxLength={2048}
              aria-label={tr('Ссылка или запрос SoundCloud')}
              placeholder={tr('Трек, плейлист, автор или запрос')}
              value={value}
              onChange={(event) => edit(event.target.value)}
            />
            {value && (
              <IconButton
                title={tr('Очистить')}
                type="button"
                icon={X}
                onClick={() => {
                  edit('')
                  input.current?.focus()
                }}
              />
            )}
          </label>
          {query && (
            <Choice
              aria-label={tr('Раздел SoundCloud')}
              value={category}
              onChange={(e) => selectCategory(e.target.value)}
            >
              <option value="soundcloudSearch">{tr('Треки')}</option>
              <option value="soundcloudSets">{tr('Плейлисты')}</option>
              <option value="soundcloudPeople">{tr('Авторы')}</option>
            </Choice>
          )}
          {busy ? (
            <Button
              key="cancel"
              type="button"
              icon={X}
              onClick={(event) => {
                event.preventDefault()
                stop()
              }}
            >
              {tr('Отмена')}
            </Button>
          ) : (
            <Button
              key="open"
              type="submit"
              primary
              disabled={!value.trim() || (!query && blocked)}
              icon={query ? ExternalLink : undefined}
            >
              {query ? tr('Искать на сайте') : tr('Открыть плеер')}
            </Button>
          )}
        </form>
      ) : (
        <iframe
          className="scFrame"
          title={tr('Официальный плеер SoundCloud')}
          sandbox="allow-scripts allow-same-origin"
          referrerPolicy="no-referrer"
          allow="autoplay 'none'; clipboard-read 'none'; clipboard-write 'none'; camera 'none'; microphone 'none'; geolocation 'none'"
          height={player.playlist ? 370 : 166}
          src={player.src}
          onLoad={() => setWaiting(false)}
        />
      )}
      {(busy || waiting) && (
        <p role="status">
          <LoaderCircle className="spin" size={16} />
          {tr('Загрузка…')}
        </p>
      )}
      {error && (
        <p role="alert">
          {error === 'expired' ? soundCloudSessionMessage(settings.language) : tr(errors[error])}
        </p>
      )}
      {!settings.privateMode && !busy && (
        <SoundCloudLinks
          {...{ link, active, query, category, bookmarks, setBookmarks }}
          disabled={blocked}
          choose={(url) => openLink(soundCloudLink(url))}
        />
      )}
      {!query && !active && !busy && (
        <details className="scNetwork">
          <summary>{tr('Подключение SoundCloud')}</summary>
          <label>
            <input
              type="checkbox"
              checked={assistance}
              disabled={busy}
              onChange={(event) => change({ soundCloudAssist: event.target.checked })}
            />
            {tr('Подбирать запасные адреса через noctlume')}
          </label>
          <small>
            {tr(
              'При сбое сервер noctlume подскажет адреса SoundCloud. Ссылка и музыка остаются между вами и SoundCloud. Настройки Windows не меняются.',
            )}
          </small>
          <CheckNetwork key={String(assistance)} assistance={assistance} />
          <label>
            <input type="checkbox" checked={comments} onChange={(e) => showComments(e.target.checked)} />
            {tr('Показывать комментарии в плеере, если автор разрешил')}
          </label>
        </details>
      )}
      {active && route?.assisted && <small>{tr('Используется запасной адрес SoundCloud')}</small>}
      {active && route?.available === false && (
        <small>{tr('Подбор адресов недоступен. Используется обычное подключение.')}</small>
      )}
      {blocked && !query ? (
        <div className="scActions">
          <p>
            {tr('Виджет использует обычный вывод Windows. Освободите устройство WASAPI, чтобы его открыть.')}
          </p>
          <Button
            disabled={integration.busy}
            onClick={() => (p.direct ? p.stopDirect() : integration.toggle(false))}
          >
            {tr('Перейти на обычный вывод')}
          </Button>
        </div>
      ) : (
        <p className="scHint">
          {active
            ? tr(
                'Управляйте музыкой в виджете. При выходе из раздела или запуске основной очереди он закроется.',
              )
            : query
              ? tr('Поиск откроется на сайте SoundCloud в браузере. Вставьте сюда ссылку из результатов.')
              : tr(
                  'Для публичной ссылки откроется плеер SoundCloud. Основная очередь встанет на паузу. Адрес не сохраняется в истории.',
                )}
        </p>
      )}
      <div className="scActions">
        <small>{tr('Встраивание разрешает автор. Для треков Go доступно 30 секунд.')}</small>
        {(active || error) && link && link.kind !== 'short' && (
          <Button icon={ExternalLink} onClick={() => external('soundcloud', link.url)}>
            {tr('Открыть в браузере')}
          </Button>
        )}
      </div>
      {active && link && link.kind !== 'short' && (
        <details className="scNetwork">
          <summary>{tr('Ещё на сайте SoundCloud')}</summary>
          <div className="scMore">
            {[
              ['soundcloudTracks', 'Автор'],
              ['soundcloudReleases', 'Альбомы'],
              ['soundcloudReposts', 'Репосты'],
              ['soundcloudLikes', 'Лайки'],
              ...(link.kind === 'tracks' ? [['soundcloud', 'Похожие треки']] : []),
            ].map(([action, title]) => (
              <Button key={action} icon={ExternalLink} onClick={() => external(action, link.url)}>
                {tr(title)}
              </Button>
            ))}
          </div>
        </details>
      )}
    </section>
  )
}

function CheckNetwork({ assistance }) {
  const [busy, checking] = useState(false)
  const [result, set] = useState()
  const pending = useRef(null)
  function cancel() {
    const ticket = pending.current
    pending.current = null
    if (ticket) call('soundcloudCancelCheck', ticket).catch(() => {})
  }
  function stopCheck() {
    cancel()
    checking(false)
  }
  useLayoutEffect(() => cancel, [])
  const message = {
    direct: tr('Напрямую'),
    backup: tr('Запасной адрес'),
    unavailable: tr('Нет ответа'),
  }
  async function check() {
    if (pending.current) return
    const ticket = crypto.randomUUID()
    pending.current = ticket
    set(undefined)
    checking(true)
    try {
      const next = await call('soundcloudCheck', assistance, ticket)
      if (pending.current === ticket && next !== false) set(next || {})
    } catch {
      if (pending.current === ticket) set({})
    } finally {
      if (pending.current === ticket) {
        pending.current = null
        checking(false)
      }
    }
  }
  return (
    <div className="scTest">
      {busy ? (
        <>
          <Button icon={X} onClick={stopCheck}>{tr('Отмена')}</Button>
          <small aria-live="polite">{tr('Проверка…')}</small>
        </>
      ) : (
        <Button onClick={check}>{tr('Проверить подключение')}</Button>
      )}
      {result && (
        <div role="status">
          {Object.entries({ metadata: 'Ссылки', player: 'Плеер', api: 'Каталог', assets: 'Оформление' }).map(
            ([key, title]) => (
              <span key={key}>
                {tr(title)} · {message[result[key]] || message.unavailable}
              </span>
            ),
          )}
          <small>
            {tr(
              'Проверяется защищённое соединение с сервисом. Доступность конкретной записи определяет SoundCloud.',
            )}
          </small>
        </div>
      )}
    </div>
  )
}
