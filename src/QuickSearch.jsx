import {
  forwardRef,
  useEffect,
  useId,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react'
import { createPortal } from 'react-dom'
import {
  ArrowUpLeft,
  AudioLines,
  Clock3,
  Command,
  Disc3,
  ListMusic,
  Music2,
  Search,
  Settings2,
  UserRound,
  X,
} from 'lucide-react'
import { IconButton } from './panels'
import { saved } from './player'
import { presets } from './audio'
import { presetChange } from './equalizerGrid.mjs'
import { catalogRoute } from './localCatalog.mjs'
import { tr } from './uiText.mjs'
import { findTop, mergeSearch, recentQueries, sensitiveText, updateHistory } from './quickSearch.mjs'
import './quickSearch.css'

const fields = (item) => [item.title, item.artist, item.album]
const tabs = [
  ['eq', 'Эквалайзер'],
  ['audio', 'Качество звука'],
  ['play', 'Воспроизведение'],
  ['fx', 'Эффекты'],
  ['connect', 'Горячие клавиши'],
  ['data', 'Хранилище'],
  ['account', 'Профиль'],
  ['look', 'Оформление'],
  ['eco', 'Экономичный режим'],
]
const ranked = (items, term, n) =>
  term
    ? findTop(
        items.map((item) => [item.title, item.hint]),
        term,
        n,
      ).map(({ i }) => items[i])
    : items.slice(0, n)

// Use one background index per library snapshot. Post small batches on demand,
// and discard the worker after a quiet minute. No file paths enter the worker.
function useMatches(files, text) {
  const [result, setResult] = useState(null)
  const session = useRef()
  const generation = useRef(0)
  useEffect(
    () => () => {
      session.current?.worker.terminate()
      session.current = null
    },
    [files],
  )
  useEffect(() => {
    const ticket = ++generation.current
    if (!text || !files.length) {
      session.current?.worker.postMessage({ ticket, text: '' })
      const expiry = setTimeout(() => {
        session.current?.worker.terminate()
        session.current = null
        setResult(null)
      }, 60000)
      return () => clearTimeout(expiry)
    }
    function small() {
      if (ticket === generation.current)
        setResult({ files, text, hits: findTop(files.slice(0, 1000).map(fields), text, 12) })
    }
    if (files.length <= 1000) {
      small()
      return
    }
    function fail() {
      if (session.current?.files !== files) return
      const { worker, fallback } = session.current
      session.current = null
      worker.terminate()
      fallback()
    }
    if (!session.current) {
      let worker
      try {
        worker = new Worker(new URL('./quickSearch.worker.js', import.meta.url), { type: 'module' })
      } catch {
        small()
        return
      }
      session.current = { worker, files }
      worker.onerror = fail
      function batch(at) {
        if (at < files.length) worker.postMessage({ rows: files.slice(at, at + 1400).map(fields) })
      }
      worker.onmessage = ({ data }) => {
        if (session.current?.worker !== worker) return
        if (data.next != null) batch(data.next)
        if (data.ticket === generation.current)
          setResult({ files, text: session.current.text, hits: data.hits })
      }
      batch(0)
    }
    session.current.text = text
    session.current.fallback = small
    session.current.worker.postMessage({ text, ticket })
  }, [text, files])
  return result?.files === files && result.text === text ? result.hits : []
}

function useCatalogMatches(text, preview) {
  const [results, set] = useState(null)
  useEffect(() => {
    if (!text) return
    const controller = new AbortController()
    const timer = setTimeout(async () => {
      try {
        const page = await preview.suggest(text, controller.signal)
        if (!controller.signal.aborted)
          set({
            text,
            preview,
            tracks: (page?.tracks || []).filter((t) => t?.id && t.title && !t.unavailable).slice(0, 4),
          })
      } catch {
        // The full search on Enter has error UI and an explicit retry.
        if (!controller.signal.aborted) set(null)
      }
    }, 420)
    return () => {
      clearTimeout(timer)
      controller.abort()
    }
  }, [text, preview])
  return text && results?.text === text && results.preview === preview ? results.tracks : []
}

export function quickProfiles(p) {
  return [
    ...p.soundProfiles.map((item) => ({
      title: item.name,
      apply: () => p.applySoundProfile(item.id),
    })),
    ...Object.entries(presets).map(([name, values]) => ({
      title: tr(name),
      apply: () => p.previewSound({ ...p.eq, ...presetChange(p.eq, values) }),
    })),
  ]
}

export const QuickSearch = forwardRef(function QuickSearch(
  {
    query,
    setQuery,
    runSearch,
    preview,
    signedIn,
    Lens,
    onClear,
    onResults,
    files,
    localIndex,
    lists,
    privateMode,
    p,
    go,
    configure,
    openPanel,
    notice,
    route,
    original,
  },
  ref,
) {
  const input = useRef()
  const listId = useId()
  const menu = useRef()
  const [open, setOpen] = useState(false)
  const [cursor, setCursor] = useState(null)
  const [edited, typeText] = useState(null)
  const [history, setHistory] = saved('searchHistory', [])
  const [bounds, setBounds] = useState()
  const previous = useRef()
  const compose = useRef(false)
  const command = query.trimStart().startsWith('>')
  const term = (command ? query.trimStart().slice(1) : query).trim()
  const enabled = open && !sensitiveText(term) && term.length <= 160
  const music = enabled && !command
  const matches = useMatches(files, music ? term : '')
  const keepLocal = privateMode || (route.keepLocal && route.text === term)
  const onlineTerm =
    music && signedIn && !keepLocal && edited === query && term.length >= 3 ? term : ''
  const suggestions = useCatalogMatches(onlineTerm, preview)
  const recent = useMemo(() => (privateMode ? [] : recentQueries(history)), [history, privateMode])
  const close = () => {
    typeText(null)
    setOpen(false)
    setCursor(null)
  }
  const focusInput = () => input.current?.focus({ preventScroll: true })
  useImperativeHandle(ref, () => ({
    focus: focusInput,
    open() {
      if (input.current !== document.activeElement) previous.current = document.activeElement
      focusInput()
      input.current?.select()
      setOpen(true)
      setCursor(null)
    },
    remember(value) {
      if (!privateMode) setHistory((old) => updateHistory(old, value))
    },
  }))
  useLayoutEffect(() => {
    close()
  }, [route])
  useLayoutEffect(() => {
    if (!open) return
    const resize = () => {
      const rect = input.current?.parentElement?.getBoundingClientRect()
      if (!rect) return
      const width = Math.min(window.innerWidth - 24, Math.max(rect.width, 390))
      setBounds({
        width,
        left: Math.max(12, Math.min(rect.left, innerWidth - width - 12)),
        top: rect.bottom + 7,
      })
    }
    const hide = (e) => {
      if (!input.current?.parentElement?.contains(e.target) && !menu.current?.contains(e.target)) close()
    }
    resize()
    window.addEventListener('resize', resize)
    window.addEventListener('pointerdown', hide, true)
    window.addEventListener('focusin', hide)
    window.addEventListener('blur', close)
    return () => {
      window.removeEventListener('resize', resize)
      window.removeEventListener('pointerdown', hide, true)
      window.removeEventListener('focusin', hide)
      window.removeEventListener('blur', close)
    }
  }, [open])

  const listHits = useMemo(
    () =>
      music && term
        ? findTop(
            lists.map((item) => [item.title]),
            term,
            3,
          ).map((hit) => lists[hit.i])
        : [],
    [music, term, lists],
  )
  const rows = []
  function add(group, Icon, title, action, hint = '', remove, key = group + '\0' + title) {
    rows.push({ key, group: tr(group), Icon, title, action, hint, remove })
  }
  if (enabled) {
    if (music) {
      const local = new Map(matches.slice(0, 5).map(({ i, score }) => [files[i], score]))
      for (const t of mergeSearch([...local.keys()], suggestions)) {
        const score = local.get(t)
        add(
          'Музыка',
          Music2,
          t.title,
          () => {
            if (!keepLocal) setHistory((old) => updateHistory(old, term))
            p.play([original(t)], 0)
          },
          [t.artist, score >= 400 ? tr('Похожее написание') : score >= 240 ? tr('Другая раскладка') : '']
            .filter(Boolean)
            .join(' · '),
          undefined,
          'track:' + t.id,
        )
      }
      const cards = new Set()
      for (const { i } of matches) {
        for (const kind of ['artist', 'album']) {
          if (cards.has(kind)) continue
          const link = catalogRoute(files[i], kind, localIndex)
          if (link && findTop([[link.title]], term).length) {
            add(
              'Музыка',
              kind === 'artist' ? UserRound : Disc3,
              link.title,
              () => go(link),
              tr(kind === 'artist' ? 'Артист' : 'Альбом'),
            )
            cards.add(kind)
          }
        }
      }
      for (const item of listHits)
        add('Плейлисты', ListMusic, item.title, () => go({ kind: 'list', id: item.id, title: item.title }))
      for (const entry of recent
        .filter((e) => !term || e.text.toLowerCase().includes(term.toLowerCase()))
        .slice(0, term ? 2 : 5)) {
        add(
          'Недавние запросы',
          Clock3,
          entry.text,
          () => runSearch(entry.text, entry.source === 'На устройстве'),
          '',
          () => {
            setHistory((old) => updateHistory(old, entry.text, true))
            setCursor(null)
            focusInput()
          },
        )
      }
      if (!term && recent.length)
        add('Недавние запросы', X, tr('Очистить историю поиска'), () => setHistory([]))
    }
    const actions = [
      ['Открыть текст', () => openPanel('lyrics')],
      ['Открыть очередь', () => openPanel('queue')],
      [
        'Таймер на 30 минут',
        () => {
          p.setSleep(Date.now() + 1800000)
          notice(tr('Таймер на 30 минут'))
        },
      ],
      ...(p.sleep ? [['Выключить таймер', () => p.setSleep(null)]] : []),
      ...(p.canUndoSoundProfile ? [['Вернуть прежний звук', p.undoSoundProfile]] : []),
      ['Статистика', () => go('stats')],
      ['Плейлисты', () => go('lists')],
      ['Мне нравится', () => go('likes')],
      ['История', () => go('history')],
      ['Мои файлы', () => go('files')],
      ['Главная', () => go('home')],
    ].map(([label, action]) => ({ title: tr(label), action }))
    if (command || term) {
      for (const item of ranked(actions, term, command ? actions.length : 3))
        add('Действия', Command, item.title, item.action)
      const profiles = quickProfiles(p).map((item) => ({ ...item, hint: tr('Профиль звука') }))
      for (const profile of ranked(profiles, term, command ? profiles.length : 3))
        add(
          'Профили звука',
          AudioLines,
          profile.title,
          () => {
            if (profile.apply()) notice(profile.title)
          },
          p.direct ? tr('Сначала завершите WASAPI Direct') : '',
        )
      for (const item of ranked(
        tabs.map(([tab, name]) => ({ title: tr(name), tab })),
        term,
        command ? tabs.length : 3,
      ))
        add('Настройки', Settings2, item.title, () => configure(item.tab))
    } else {
      add(
        'Действия',
        Command,
        tr('Все команды'),
        () => {
          setQuery('> ')
          setOpen(true)
          setCursor(null)
          focusInput()
        },
        '>',
      )
    }
  }
  const visible = enabled && !!bounds && rows.length > 0
  // Background indexing and online suggestions can insert rows while the user is navigating.
  const selected = !cursor && command ? 0 : rows.findIndex((row) => row.key === cursor)
  useLayoutEffect(() => {
    if (visible && selected >= 0)
      document.getElementById(listId + '-' + selected)?.scrollIntoView({ block: 'nearest' })
  }, [visible, selected, listId])
  function choose(i) {
    const row = rows[i]
    if (!row) return
    close()
    if (command) setQuery('')
    row.action()
  }
  function keyDown(e) {
    if (e.nativeEvent.isComposing || compose.current) return
    const key = e.key
    if (key === 'Escape' && open) {
      e.preventDefault()
      e.stopPropagation()
      close()
      if (command) setQuery('')
      if (previous.current?.isConnected && previous.current !== document.body)
        previous.current.focus({ preventScroll: true })
      previous.current = null
      return
    }
    if (visible) {
      if (key === 'ArrowDown' || key === 'ArrowUp') {
        e.preventDefault()
        const next =
          selected < 0
            ? key === 'ArrowDown'
              ? 0
              : rows.length - 1
            : (selected + rows.length + (key === 'ArrowDown' ? 1 : -1)) % rows.length
        setCursor(rows[next].key)
        return
      }
      if (key === 'Delete' && rows[selected]?.remove) {
        e.preventDefault()
        rows[selected].remove()
        return
      }
      if (key === 'Enter' && rows[selected]) {
        e.preventDefault()
        choose(selected)
        return
      }
    }
    if (key === 'ArrowDown' && route.kind === 'search') {
      e.preventDefault()
      close()
      onResults()
    }
    if (key === 'Tab') close()
  }
  return (
    <form
      className="search"
      data-glass-host=""
      onSubmit={(e) => {
        e.preventDefault()
        if (command || compose.current) return
        close()
        runSearch()
      }}
    >
      <Lens />
      <Search />
      <input
        ref={input}
        role="combobox"
        aria-controls={visible ? listId : undefined}
        aria-expanded={visible}
        aria-autocomplete="list"
        aria-activedescendant={visible && rows[selected] ? listId + '-' + selected : undefined}
        aria-label={tr('Поиск музыки')}
        placeholder={tr('Поиск музыки')}
        value={query}
        autoComplete="off"
        onKeyDown={keyDown}
        onCompositionStart={() => {
          compose.current = true
        }}
        onCompositionEnd={() => {
          compose.current = false
          setOpen(true)
        }}
        onChange={(e) => {
          setQuery(e.target.value)
          typeText(e.target.value)
          setCursor(null)
          setOpen(!compose.current)
        }}
      />
      {query ? (
        <IconButton
          title={tr('Очистить')}
          icon={X}
          type="button"
          onClick={() => {
            setQuery('')
            close()
            onClear()
            focusInput()
          }}
        />
      ) : (
        <kbd>Ctrl K</kbd>
      )}
      {visible &&
        createPortal(
          <div
            className="quickResults"
            ref={menu}
            style={bounds}
            role="listbox"
            id={listId}
            aria-label={tr('Подсказки поиска')}
            onMouseDown={(e) => e.preventDefault()}
          >
            {rows.map(({ title, group, Icon, hint, remove }, i) => (
              <div key={i}>
                {rows[i - 1]?.group !== group && (
                  <small className="quickSection" aria-hidden="true">
                    {group}
                  </small>
                )}
                <div
                  role="option"
                  aria-selected={selected === i}
                  id={listId + '-' + i}
                  className="quickRow"
                  onClick={() => choose(i)}
                >
                  <Icon size={16} aria-hidden="true" />
                  <span>{title}</span>
                  {hint && <small>{hint}</small>}
                  {remove ? (
                    <button
                      type="button"
                      tabIndex={-1}
                      aria-label={tr('Удалить запрос') + ' ' + title}
                      onClick={(e) => {
                        e.stopPropagation()
                        remove()
                      }}
                    >
                      <X size={14} />
                    </button>
                  ) : (
                    <ArrowUpLeft className="quickArrow" size={14} aria-hidden="true" />
                  )}
                </div>
              </div>
            ))}
          </div>,
          document.body,
        )}
    </form>
  )
})
