import { tr, selectLanguage, trStatus, uiLocale } from './uiText.mjs'
import { coverUrl } from './host'
import { useMemo, useEffect, useRef, useState, useLayoutEffect } from 'react'
import { filterTracks, matchesFilter } from './filterTracks.mjs'
import { useListView } from './views'
import { canIndex, otherLayout } from './librarySearch.mjs'
import { activeSlot, sharedTracks } from './playlistView.mjs'
import { TrackWindow } from './TrackWindow.jsx'
import { createRoot } from 'react-dom/client'
import { flushSync } from 'react-dom'
import {
  ScanLine,
  Library,
  Users,
  Share2,
  Info,
  Pin,
  FolderPlus,
  ArrowDownToLine,
  AudioLines,
  House,
  Heart,
  History,
  FolderOpen,
  Settings2,
  ListMusic,
  Plus,
  UserRound,
  ListEnd,
  ListPlus,
  Search,
  ChevronLeft,
  ChevronRight,
  X,
  Play,
  Pause,
  SkipBack,
  SkipForward,
  Shuffle,
  Repeat,
  Repeat1,
  Mic2,
  SlidersVertical,
  Ellipsis,
  ArrowUp,
  ArrowDown,
  Trash2,
  Sparkles,
  Disc3,
  Check,
  Star,
  Radio,
  LoaderCircle,
  Timer,
  CloudUpload,
  Pencil,
  RefreshCw,
  ChevronDown,
  LogOut,
  CheckCircle2,
  Copy,
} from 'lucide-react'
import {
  PagePills,
  Button,
  IconButton as Icon,
  Tabs,
  Switch,
  Equalizer,
  Lyrics,
  Editor,
  Modal,
} from './panels'
import { GlassTabs } from './components/liquid-glass/glass-tabs'
import { GlassLayer } from './components/liquid-glass/glass-layer'
import { Fabric } from './graphics'
import { engine, call, saved, unique, usePlayer, clock } from './player'
import { initialize, writer, releaseInitialState, storedValue } from './storage.mjs'
import { Mix, Sleep } from './mix.jsx'
import { Sense } from './Sense.jsx'
import { Replay } from './Replay.jsx'
import './style.css'
import { Stats, LibraryTools, Versions, SmartList, LiveView, useIntegrations } from './collection'
import { useSeparation } from './separate'
import { fresh, selectVersion, discover } from './library.mjs'
import { catalogRoute, createLocalCatalog, isLocalPage, localSearchTabs, sortCards } from './localCatalog.mjs'
import './collection.css'
import './finish.css'
import './desktop.css'
import './noctlume.css'
import { SilverSettings, ListeningRoom, Compare } from './ListeningRoom'
import { Home, Customize, defaultLayout, layoutOf } from './Home'
import { Inspector } from './Inspector'
import { Profiles, Sharing, Transfer, pending, transition } from './Profiles'
import { LibraryHealth } from './LibraryHealth'
import { personalLibrary } from './fileTags.mjs'
import { PlaylistFiles } from './PlaylistFiles'
import { Backups, FolderTools, ReindexTags, useLibraryScan, ServiceStatus } from './LibraryCare'
import { WindowButtons } from './WindowButtons'
import { Island } from './Island'
import { FooterTools } from './FooterTools'
import { Preferences, SettingsRail, Tools } from './settings'
import { releaseRepo, useExperience } from './events'
import { CloudPanel, usePersonalCloud } from './CloudPanel'
import { Ambience } from './ambience'
import { useAnalysis } from './analyser'
import { note } from './analysis.mjs'
import { Surface } from './surface'
import { SignalPath } from './SignalPath'

const emptyDB = { tracks: {}, albums: {}, count: 0 }
const titles = {
  home: 'Главная',
  browse: 'Поиск',
  library: 'Медиатека',
  shared: 'Общий плейлист',

  stats: 'Статистика',
  tools: 'Медиатека',
  smart: 'Умные плейлисты',
  live: 'Визуализатор',
  likes: 'Мне нравится',
  history: 'История',
  files: 'Мои файлы',
  lists: 'Плейлисты',
  versions: 'Оригиналы',
  queue: 'Очередь',
  chart: 'Чарт Яндекс Музыки',
  search: 'Поиск',
  settings: 'Настройки',
}
const nav = [
  ['home', House],
  ['browse', Search],
  ['library', Library],
  ['likes', Heart],
  ['lists', ListMusic],
  ['history', History],
  ['files', FolderOpen],
  ['versions', Sparkles],
]
const makeNavigation = () => nav.map(([key, I]) => ({
  value: key,
  icon: <I />,
  label: tr(titles[key]),
  'aria-label': tr(titles[key]),
}))
const defaults = {
  originals: true,
  autoplay: true,
  motion: true,
  quality: 'best',
  fade: 0,
  rate: 1,
  tray: false,
  updates: true,
  repo: releaseRepo,
}
const merge = (base, values) => ({
  ...base,
  ...Object.fromEntries(
    Object.entries(values || {}).filter(([, v]) => v !== undefined && v !== '' && v !== 0),
  ),
})
const shuffleRows = (rows) =>
  rows
    .map((x) => [Math.random(), x])
    .sort(([a], [b]) => a - b)
    .map(([, row]) => row)
const albumSize = () => (window.devicePixelRatio > 1 || window.innerWidth > 1450 ? 400 : 200)
function Cover({ item, size = 100 }) {
  const cover = coverUrl(item?.cover)
  const [failed, set] = useState('')
  const preview =
    cover && /^https:\/\/avatars\.yandex\.(net|ru)\//i.test(cover)
      ? cover.replace(/\/400x400$/, '/' + size + 'x' + size)
      : cover
  const src = failed === preview ? cover : preview
  return (
    <span className={'cover ' + (['artist', 'localArtist'].includes(item?.kind) ? 'artist' : '')}>
      {src && failed !== cover ? (
        <img src={src} alt="" decoding="async" draggable="false" loading="lazy" onError={() => set(src)} />
      ) : (
        <Disc3 />
      )}
    </span>
  )
}
const optics = {
  bendMode: 'bezel',
  refraction: -3.55,
  bendDepth: 0.98,
  zoom: 1.045,
  rimShine: 0.76,
  bevel: 2.1,
  reflection: 1.6,
  mirror: 1.36,
  fresnel: 1.42,
  rim: 1.2,
  frostEdge: 0.32,
  borderAlpha: 0.11,
  borderColor: '#fff',
  borderWidth: 1,
  dispersion: 0,
  caustic: 0,
  rimWidth: 1.12,
}
function Lens() {
  return <GlassLayer material="clear" tint={0.39} blur={2} optics={optics} />
}
function CopyCode({ value }) {
  const [status, setStatus] = useState('')
  return (
    <>
      <button
        className="code"
        aria-label={tr("Скопировать код")}
        onClick={async () => {
          try {
            await call('copyCode', value)
            setStatus('Скопировано')
          } catch (e) {
            setStatus(e.message.split('Error: ').at(-1))
          }
        }}
      >
        {value}
        {status === 'Скопировано' ? <Check /> : <Copy />}
      </button>
      <small role="status">{trStatus(status) || tr("Нажмите на код, чтобы скопировать")}</small>
    </>
  )
}
function Avatar({ account }) {
  const [failed, setFailed] = useState(null)
  const src = account ? account.avatar : './icon.png'
  return (
    <span className="avatar">
      {src && src !== failed ? (
        <img src={src} alt="" onError={() => setFailed(src)} />
      ) : (
        account?.name?.slice(0, 1).toUpperCase() || '♪'
      )}
    </span>
  )
}
function App({ warning }) {
  const [stored, setSettings] = saved('settings', defaults)
  const settings = { ...defaults, ...stored }
  const language = settings.language === 'en' ? 'en' : 'ru'
  const navigation = useMemo(makeNavigation, [language])
  useLayoutEffect(() => {
    document.documentElement.lang = language
  }, [language])
  const [reduced, setReduced] = useState(() => matchMedia('(prefers-reduced-motion: reduce)').matches)
  useEffect(() => {
    const media = matchMedia('(prefers-reduced-motion: reduce)')
    const update = () => setReduced(media.matches)
    media.addEventListener('change', update)
    return () => media.removeEventListener('change', update)
  }, [])
  const movement = settings.motion && !reduced
  const change = (opts) => {
    if (Object.hasOwn(opts, 'language')) selectLanguage(opts.language)
    setSettings((s) => ({ ...s, ...opts }))
  }
  const service = tr('Яндекс Музыка')
  const [chart, setChart] = useState([])
  const [versionsOffline, setVersionsOffline] = useState(false)
  const [profile, setProfile] = useState(() => storedValue('profile', {}))
  const [account, setUser] = useState(profile.account)
  const [layout, storeLayout] = saved('homeLayout', defaultLayout)
  const [welcome, setWelcome] = useState(() => (storedValue('firstLaunch', false) ? 'offer' : 'existing'))
  const focusStart = useRef(false)
  const [draft, setDraft] = useState(null)
  const [drawer, setDrawer] = useState('')
  const [searchRetry, retrySearch] = useState(0)
  const [libTab, setLibTab] = useState('Списки')
  const [albumOrder, setAlbumOrder] = useState('title')
  const surface = layoutOf(draft || layout)
  const saveLayout = () => {
    storeLayout(surface)
    setDraft(null)
    setDrawer('')
  }
  const inspect = (view) => {
    if (drawer === 'home') setDraft(null)
    setDrawer(drawer === view ? '' : view)
  }
  const customize = () => {
    if (drawer === 'home') saveLayout()
    else {
      setDraft(surface)
      setDrawer('home')
    }
  }
  const [code, setCode] = useState(null)

  const [db, setDB] = useState(emptyDB)
  const [choices, setChoices] = saved('choices', {})
  const [custom, setCustom] = saved('edits', {})
  const [albums, setAlbums] = saved('albumEdits', {})
  const [likes, setLikes] = saved('likes', [])
  const [cloud, setCloud] = useState({ tracks: [], playlists: [] })
  const [lists, setLists] = saved('lists', [])
  const [files, replaceFiles] = useState(() => storedValue('files', []))
  const [fileRules, replaceRules] = useState(() => storedValue('fileRules', []))
  const libraryScan = useLibraryScan({ setFiles: replaceFiles, notice })
  const [fileTags, setFileTags] = useState(() => storedValue('fileTags', {}))
  const tagged = useMemo(() => personalLibrary(files, fileTags), [files, fileTags])
  const localIndex = useMemo(() => new Map(tagged.files.map((t) => [t.id, t])), [tagged])
  const localCatalog = useMemo(() => createLocalCatalog(tagged.files), [tagged])
  const savingTags = useRef(false)
  async function commitTags(next) {
    if (savingTags.current) throw Error(tr('Сохранение…'))
    savingTags.current = true
    try {
      await writer.flush()
      await call('storageWrite', { fileTags: next })
      setFileTags(next)
    } finally {
      savingTags.current = false
    }
  }
  function setFiles(update) {
    const filesNext = update(files)
    replaceFiles(filesNext)
    writer.put({ files: filesNext })
  }
  const [modal, show] = useState(() => (pending(profile, files) ? { kind: 'transfer' } : null))
  const [mini, setMini] = useState(false)
  const beforeIsland = useRef(null)
  const [focus, storeFocus] = useState(false)
  const beforeRoom = useRef(null)
  function setFocus(show) {
    if (show && !beforeRoom.current)
      beforeRoom.current = { top: main.current?.scrollTop || 0, route, active: document.activeElement }
    storeFocus(show)
  }
  const [stack, setStack] = useState(() =>
    surface.start === 'home' ? [{ kind: 'home' }] : [{ kind: 'home' }, { kind: surface.start }],
  )
  const [future, setFuture] = useState([])
  const route = stack.at(-1),
    page = route.kind
  // A local query must stay local when history is revisited after a source change.
  const defaultSource = ['Яндекс', 'На устройстве'].includes(settings.searchSource) ? settings.searchSource : 'Все'
  const source = page === 'search' ? route.searchSource : defaultSource
  const localOnly = source === 'На устройстве'
  const localPage = isLocalPage(page)
  const localDetails = useMemo(() => {
    const details = localCatalog.page(route)
    if (details) details.tracks = details.tracks.map(tagged.source)
    return details
  }, [localCatalog, tagged, route])
  const [content, setContent] = useState(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [toast, setToast] = useState('')
  const [query, setQuery] = useState('')
  const [tab, setTab] = useState('Треки')
  const [filter, setFilter] = useState('')
  const [modalText, setModalText] = useState('')
  const [pageSize, setPageSize] = useState(100)
  const [progress, setProgress] = useState('')
  const [cache, setCache] = useState(0)
  const [retry, setRetry] = useState(0)

  const [chartError, setChartError] = useState(false)
  const [listBusy, setListBusy] = useState(false)
  const [listError, setListError] = useState('')
  const [likesError, setLikesError] = useState('')
  const [libraryBusy, setLibraryBusy] = useState(false)
  const search = useRef(),
    main = useRef(),
    timer = useRef(),
    events = useRef()
  function notice(message) {
    clearTimeout(timer.current)
    setToast(trStatus(message?.replace(/^.*?Error: /g, ''))?.slice(0, 200))
    timer.current = setTimeout(() => setToast(''), 4200)
  }
  function failed(e) {
    notice(e.message)
  }
  function resolve(t) {
    if (!t) return null
    if (t.file && !t.pinned && localIndex.has(t.id)) {
      const current = localIndex.get(t.id)
      if (current !== t && current.file === t.file) t = { ...t, ...current }
    }
    if (t.pinned || (!settings.originals && !choices[t.id])) return t
    return selectVersion(t, choices[t.id], db.tracks[t.id], custom[t.id], merge)
  }
  const p = usePlayer({ resolve, notice, settings, chart, files, change })
  const now = p.selected
  const personal = usePersonalCloud({ account, p, files, settings, change, lists, setLists, saveList, notice, reloadProfile })
  const stems = useSeparation(p, notice)
  const integration = useIntegrations(p, settings, notice)
  const experience = useExperience(settings, p, notice)
  const analysis = useAnalysis(p, settings, notice, resolve)
  p.analysis.current = analysis.info
  const motion = movement && !experience.hidden
  const [folder, chooseFolder] = useState('')
  const [folders, storeFolders] = saved('folders', [])
  const section = route.tab || 'account'
  const configure = (tab) => go({ kind: 'settings', tab })
  const [formats, setFormats] = useState({})
  const [rules, setRules] = saved('rules', [])
  const [mood, setMood] = useState('')
  const [finding, setFinding] = useState(false)
  const [scan, setScan] = useState(null)
  const scanKey = useRef(0)
  useEffect(() => {
    scanKey.current++
    setScan(null)
    setFormats({})
  }, [account?.uid])
  async function scanRows(rows) {
    const key = ++scanKey.current
    const tracks = unique(rows).filter((t) => !t.file && /^\d{1,18}$|^[a-f\d-]{36}$/i.test(t.id))
    setScan([0, tracks.length])
    for (const [i, t] of tracks.entries()) {
      if (key !== scanKey.current) return

      const tag = await call('scanQuality', t.id).catch(() => null)
      if (key !== scanKey.current) return
      setScan([i + 1, tracks.length])
      setFormats((prev) => ({ ...prev, [t.id]: tag || prev[t.id] || 'Недоступно' }))
      await new Promise((resolve) => setTimeout(resolve, 300))
    }
    if (key === scanKey.current) setScan(null)
  }
  const close = () => {
    if (modal?.kind === 'health' && savingTags.current) return
    if (modal?.kind === 'login') call('stopLogin').catch(failed)
    show(null)
    setModalText('')
  }
  useLayoutEffect(() => {
    if (focus || !beforeRoom.current) return
    const saved = beforeRoom.current
    beforeRoom.current = null
    if (saved.route === route && main.current) {
      main.current.scrollTop = saved.top
      if (saved.active?.isConnected) saved.active.focus({ preventScroll: true })
    }
  }, [focus, route])
  function go(next) {
    remember()
    if (
      drawer === 'home' ||
      window.innerWidth < 1160 ||
      next === 'settings' ||
      next?.kind === 'settings' ||
      next === 'live' ||
      next?.kind === 'live'
    ) {
      setDrawer('')
      setDraft(null)
    }
    const value = typeof next === 'string' ? { kind: next } : { ...next }
    setFocus(false)
    close()
    setFuture([])
    setStack((s) => [
      ...s.slice(-18),
      value.kind === 'list' ? { kind: 'list', id: value.id, title: value.title } : value,
    ])
  }
  function back() {
    if (focus) {
      setFocus(false)
      return
    }
    if (stack.length < 2) return
    remember()
    setFuture((f) => [route, ...f])
    setStack(stack.slice(0, -1))
  }
  function forward() {
    if (!future.length) return
    remember()
    setStack([...stack, future[0]])
    setFuture(future.slice(1))
  }
  function chooseSource(value) {
    if (value === source) return
    change({ searchSource: value })
    if (page === 'search') {
      const searchTab = value === 'На устройстве' && !localSearchTabs.includes(tab) ? 'Треки' : tab
      go({ ...route, searchTab, searchSource: value, number: 0 })
    }
  }
  function runSearch(text = query) {
    if (!text.trim()) return
    setQuery(text)
    go({ kind: 'search', searchTab: 'Треки', searchSource: source, text: text.trim(), number: 0 })
  }
  const login = () => {
    setCode(null)
    show({ kind: 'login' })
    call('login').catch(() => setCode({ error: 'Не удалось запросить код. Проверьте подключение и повторите вход.' }))
  }
  function refreshChart() {
    setChartError(false)
    call('chart')
      .then((rows) => {
        if (rows?.length) setChart(rows)
        else setChartError(true)
      })
      .catch(() => setChartError(true))
  }
  useEffect(() => {
    refreshChart()
    call('account')
      .then((user) => {
        if (String(user?.uid || '') !== String(profile.account?.uid || '')) reloadProfile()
      })
      .catch(failed)
    call('versions').then(setDB).catch(failed)
    releaseInitialState()
    if (warning) notice(warning)
    const storage = (e) => notice(e.detail || 'Не удалось сохранить медиатеку')
    window.addEventListener('storage-full', storage)
    const off = window.music.events((event, data) => events.current.handle(event, data))
    const keyboard = (e) => {
      if (e.ctrlKey && e.code === 'KeyK') {
        e.preventDefault()
        search.current?.focus()
        return
      }
      if (e.code === 'Escape' && events.current.mini) {
        e.preventDefault()
        if (!e.repeat) call('window', 'restore').catch(failed)
        return
      }
      if (e.code === 'F11') {
        e.preventDefault()
        if (!e.repeat && !events.current.theater) {
          if (events.current.mini)
            call('window', 'restore')
              .then(() => call('window', 'fullscreen'))
              .catch(failed)
          else call('window', 'toggleFullscreen')
        }
        return
      }
      if (e.target.closest('dialog') || document.querySelector('dialog[open]')) return
      if (e.target.closest('input,textarea,select') && e.code !== 'Escape') return
      if (e.code === 'Space' && !e.target.closest('button')) {
        e.preventDefault()
        events.current.p.toggle()
      }
      if (e.code === 'Escape') {
        if (events.current.drawer) {
          setDrawer('')
          setDraft(null)
          return
        }
        // An immersive track screen exits fullscreen when it unmounts.
        if (!events.current.theater && !document.querySelector('.room.immersive')) call('window', 'exitFullscreen')
        setFocus(false)
        events.current.leave()
      }
      if (e.ctrlKey && ['ArrowRight', 'ArrowLeft'].includes(e.key))
        events.current.p.step(e.key === 'ArrowRight' ? 1 : -1)
    }
    window.addEventListener('keydown', keyboard)
    return () => {
      off()
      window.removeEventListener('keydown', keyboard)
      window.removeEventListener('storage-full', storage)
    }
  }, [])
  events.current = {
    theater: page === 'live',
    drawer,
    mini,
    p,
    leave() {
      if (!focus && (page === 'live' || page === 'settings')) back()
    },
    handle(event, data) {
      if (event === 'account') {
        if (String(data?.uid || '') !== String(profile.account?.uid || '')) {
          reloadProfile()
          return
        }
        setUser(data)
        if (modal?.kind === 'login') {
          setCode(null)
          show(null)
        }
      }
      if (event === 'service-down') {
        setProgress('')
        if (modal?.kind === 'login') setCode({ error: 'Фоновая служба отключилась. После восстановления запросите новый код.' })
        p.disconnect()
      }
      if (event === 'service-ready') {
        p.reconnect()
        call('versions').then(setDB).catch(failed)
        if (!chart.length) refreshChart()
      }
      if (event === 'progress') setProgress(data)
      if (event === 'code') setCode(data)
      if (event === 'authError') {
        setCode({ error: data })
        if (modal?.kind !== 'login') notice(data)
      }
      if (event === 'notice') notice(data)
      if (event === 'mini') {
        if (data && !mini) beforeIsland.current = { route, top: main.current?.scrollTop || 0 }
        setMini(data)
      }
      if (event === 'format') p.reportFormat(data)
      if (event === 'versions') setDB(data)
      if (event === 'control') {
        if (data === 'mute') p.toggleMute()
        if (data === 'mini') call('window', 'mini')
        if (data === 'toggle') p.toggle()
        if (data === 'prev') p.step(-1)
        if (data === 'next') p.step()
        if (data === 'originals') change({ originals: !settings.originals })
      }
    },
  }
  useEffect(() => {
    call('tray', settings.tray)
  }, [settings.tray])
  useEffect(() => {
    if (!settings.originals) return
    const sync = () =>
      call('refresh')
        .then(() => setVersionsOffline(false))
        .catch(() => setVersionsOffline(true))
    sync()
    const timer = setInterval(sync, 600000)
    return () => clearInterval(timer)
  }, [settings.originals])
  useEffect(() => {
    if (!account?.uid) return
    let live = true
    call('avatar')
      .then((avatar) => {
        if (live) setUser((old) => old && { ...old, avatar })
      })
      .catch(() => {})
    return () => {
      live = false
    }
  }, [account?.uid, retry])
  useEffect(() => {
    setCloud({ tracks: [], playlists: [] })
  }, [account?.uid])
  useEffect(() => {
    let live = true
    setLibraryBusy(!!account)
    setListBusy(!!account)
    setListError('')
    setLikesError('')

    if (account) {
      call('playlists')
        .then(({ items, partial }) => {
          if (!live) return
          setCloud((old) => ({
            ...old,
            playlists: partial
              ? [...new Map([...old.playlists, ...items].map((x) => [x.uid + ':' + x.id, x])).values()]
              : items,
          }))
          if (partial) setListError('Загружена только часть плейлистов. Попробуйте обновить.')
        })
        .catch((e) => {
          if (live) setListError(e.message.split('Error: ').at(-1))
        })
        .finally(() => {
          if (live) setListBusy(false)
        })
      call('favorites')
        .then((tracks) => {
          if (live) setCloud((old) => ({ ...old, tracks }))
        })
        .catch((e) => {
          if (live) setLikesError(e.message.split('Error: ').at(-1))
        })
        .finally(() => {
          if (live) setLibraryBusy(false)
        })
    }
    return () => {
      live = false
    }
  }, [account?.uid, retry])
  useEffect(() => {
    let live = true
    setContent(null)
    setError('')
    setBusy(false)
    if (page === 'settings') call('cacheSize').then(setCache)
    if (page === 'browse') {
      setQuery('')
      search.current?.focus()
    }
    let request
    if (page === 'search') {
      setQuery(route.text)
      if (!localOnly) request = call('search', route.text, route.number)
    } else if (['artist', 'album', 'playlist'].includes(page)) {
      request = call(page, route.id, page === 'playlist' ? route.uid : settings.originals)
    }
    if (request) {
      setBusy(true)
      request
        .then((result) => {
          if (live) setContent(result)
        })
        .catch((e) => {
          if (live) setError(e.message.split('Error: ').at(-1))
        })
        .finally(() => {
          if (live) setBusy(false)
        })
    }
    return () => {
      live = false
    }
  }, [route, settings.originals, retry, searchRetry, localOnly])
  const favorites = useMemo(() => unique([...cloud.tracks, ...likes]), [cloud.tracks, likes])
  const library = useMemo(
    () => unique([...favorites, ...files, ...lists.flatMap((l) => l.tracks)]),
    [favorites, files, lists],
  )
  const libraryCards = useMemo(() => {
    if (page !== 'library' || !['Альбомы', 'Артисты'].includes(libTab)) return []
    const artists = libTab === 'Артисты'
    const remote = unique(
      library
        .filter((t) => !localIndex.has(t.id) && (artists ? t.artistId : t.albumId))
        .map((t) =>
          artists
            ? { id: t.artistId, title: t.artist, kind: 'artist', cover: t.cover }
            : { id: t.albumId, title: t.album, kind: 'album', artist: t.artist, cover: t.cover, year: t.year },
        ),
    )
    return sortCards(
      [...localCatalog.cards(artists ? 'artists' : 'albums'), ...remote],
      artists ? 'title' : albumOrder,
    )
  }, [page, libTab, albumOrder, library, localIndex, localCatalog])
  const likedIds = useMemo(() => new Set(favorites.map((t) => t.id)), [favorites])
  const changingLikes = useRef(new Set())
  const currentUser = useRef()
  currentUser.current = account?.uid
  const liked = (t) => likedIds.has(t.id)
  async function like(t) {
    if (changingLikes.current.has(t.id)) return
    changingLikes.current.add(t.id)
    const on = !liked(t)
    const toggle = (items) => (on ? unique([t, ...items]) : items.filter((x) => x.id !== t.id))
    try {
      if (account && !t.file && /^\d{1,18}$|^[a-f\d-]{36}$/i.test(t.id)) {
        await call('like', t.id, on)
        if (currentUser.current !== account.uid) return
        setCloud((s) => ({ ...s, tracks: toggle(s.tracks) }))
        if (!on) setLikes(toggle)
      } else setLikes(toggle)
      notice(on ? 'Добавлено в «Мне нравится»' : 'Убрано из «Мне нравится»')
    } catch (e) {
      failed(e)
    } finally {
      changingLikes.current.delete(t.id)
    }
  }
  async function importFiles() {
    try {
      if (libraryScan.busy) return
      const selected = await call('pick', 'files')
      if (selected.length) {
        setFiles((f) => unique([...selected, ...f]))
        go('files')
      }
    } catch (e) {
      failed(e)
    }
  }
  function saveList(name, rows, existing) {
    const list = {
      kind: 'list',
      folder: existing?.folder || folder,
      title: name,
      id: existing?.id || crypto.randomUUID(),
      shared: !!existing?.shared,
      pinned: !!existing?.pinned,
      tracks: rows,
      cover: rows.find((t) => t.cover)?.cover,
    }
    setLists((all) => [list, ...all.filter((x) => x.id !== list.id)])
    return list
  }
  function addTo(list, t) {
    saveList(list.title, [...list.tracks, t], list)
    close()
    notice(tr('Добавлено в «') + list.title + tr('»'))
  }
  function create(t) {
    setModalText('')
    show({ kind: 'create', item: t })
  }
  function versionsList(name, rows) {
    const title = name + ' (*)'
    const list = saveList(
      title,
      rows.map((t) => ({ ...resolve(t), pinned: true })),
      lists.find((l) => l.title === title),
    )
    go(list)
  }
  async function startWave(seed) {
    if (p.wave && !seed) return p.toggle()
    const stillCurrent = p.watchSelection()
    let rows = shuffleRows(chart)
    const key = seed?.id || rows[0]?.id
    try {
      const result = seed ? await call('similar', key) : await call('wave', account ? undefined : key)
      if (result.length) rows = result
    } catch {
      if (account && stillCurrent()) notice(tr("Волна недоступна. Включаю треки из чарта."))
    }
    if (!stillCurrent()) return
    rows = fresh(rows, p.journal, settings.noRepeat)
    if (!rows.length) rows = fresh(shuffleRows(chart), p.journal, settings.noRepeat)
    if (rows.length) p.play(rows, 0, true)
    else if (!chart.length) notice(tr("Подборка недоступна. Проверьте подключение или откройте «Мои файлы»."))
    else notice(tr("Нет новых треков. Уменьшите срок без повторов."))
  }
  const localList = lists.find((l) => l.id === route.id)
  const sharedSource = page === 'shared'
    ? profile.shared.find((l) => l.owner === route.owner && l.id === route.id)
    : null
  const sharedList = useMemo(() => sharedSource && {
    ...sharedSource,
    ...sharedTracks(
      sharedSource.tracks,
      files,
      personal.local,
      personal.connected && !account?.offline ? personal.remote : [],
    ),
  }, [sharedSource, files, personal.local, personal.remote, personal.connected, account?.offline])
  const publishing = modal?.kind === 'share' && !modal.item.shared ? modal.item.tracks : null
  const cloudOnly = useMemo(() => publishing
    ? publishing.length - sharedTracks(publishing, files).available.length
    : 0, [publishing, files])
  const details = localPage
    ? localDetails
    : page === 'shared'
      ? sharedList
      : page === 'list'
        ? localList
        : page === 'album' && settings.originals && albums[route.id]
          ? albums[route.id]
          : content
  const restored = useMemo(() => Object.values(db.albums).filter((x) => x.title), [db.albums])
  const match = (t, q) =>
    [t.title, t.artist, t.album].some(
      (v) => typeof v === 'string' && v.toLowerCase().includes(q.toLowerCase()),
    )
  const searchKeys = {
    Треки: 'tracks',
    Альбомы: 'albums',
    Артисты: 'artists',
    Плейлисты: 'playlists',
    Эпизоды: 'episodes',
  }
  const searchTab = localOnly && !localSearchTabs.includes(tab) ? 'Треки' : tab
  const category = searchKeys[searchTab]
  const found = useMemo(() => content?.[category] || [], [content, category])
  const localQuery = page === 'search' && source !== 'Яндекс' && (!route.number || localOnly)
    ? route.text || '' : null
  const indexed = category === 'tracks' && localQuery !== null && canIndex(files, localQuery)
  const [hit, setHit] = useState(null)
  useEffect(() => {
    if (!indexed) {
      setHit(null)
      return
    }
    let live = true
    async function lookup() {
      let items
      try {
        await writer.flush()
        if (!live) return
        const rows = await call('searchLocal', { text: localQuery.normalize('NFKC') })
        if (!live) return
        if (!Array.isArray(rows) || rows.some(i => !Number.isSafeInteger(i) || !files[i])) throw Error()
        items = tagged.reconcile(rows, localQuery)
      } catch {
        if (!live) return
        items = localCatalog.search('tracks', localQuery).map(tagged.source)
      }
      if (live) setHit({ tagged, text: localQuery, items })
    }
    lookup()
    return () => { live = false }
  }, [files, tagged, localCatalog, indexed, localQuery])
  const indexPending = indexed && (hit?.tagged !== tagged || hit.text !== localQuery)
  const localMatches = useMemo(() => {
    if (localQuery === null || indexPending) return []
    return indexed ? hit.items : localCatalog.search(category, localQuery).map(tagged.source)
  }, [localCatalog, tagged, localQuery, category, indexPending, indexed, hit])
  const suggestion = useMemo(() => {
    if (!localOnly || !localQuery || indexPending || localMatches.length) return ''
    const alternative = otherLayout(localQuery)
    return alternative && localCatalog.search(category, alternative).length ? alternative : ''
  }, [localOnly, localQuery, indexPending, localMatches, localCatalog, category])
  // Playback ticks must not repeatedly merge or refilter a large search result.
  const results = useMemo(() => {
    if (page !== 'search' || localOnly) return localMatches
    if (source === 'Яндекс') return found
    const extras =
      settings.originals && !route.number
        ? (category === 'albums'
            ? restored
            : category === 'tracks'
              ? Object.values(db.tracks).filter((x) => x.title && x.artist)
              : []
          ).filter((t) => match(t, route.text))
        : []
    return unique([...localMatches, ...extras, ...found])
  }, [route, source, category, localMatches, found, restored, settings.originals, db.tracks])
  const gridSearch = page === 'search' && !['tracks', 'episodes'].includes(category)
  const rows =
    {
      likes: favorites,
      files,
      history: p.history,
      queue: p.queue,
      chart,
      search: results,
      versions: Object.values(custom),
    }[page] ||
    details?.tracks ||
    []
  // The files filter is substring-based, unlike full-text search. Interrupt
  // a long scan when the user types again, navigates or changes metadata.
  const scanFilter = useMemo(() =>
    page === 'files' && filter && rows.length >= 10000 ? { rows, filter, resolve } : null,
    [page, rows, filter, settings.originals, choices, db.tracks, custom, localIndex],
  )
  const [filtered, setFiltered] = useState(null)
  const filtering = !!scanFilter && filtered?.request !== scanFilter
  useEffect(() => {
    if (!scanFilter) {
      setFiltered(null)
      return
    }
    const controller = new AbortController()
    filterTracks(scanFilter.rows, scanFilter.filter, scanFilter.resolve, { signal: controller.signal }).then(
      (items) => {
        if (items && !controller.signal.aborted) setFiltered({ request: scanFilter, items })
      },
    )
    return () => controller.abort()
  }, [scanFilter])
  // Restore focus and scroll once the saved search actually has rows to focus.
  const { remember, focusIn, trackWindow } = useListView(
    main,
    route,
    filter,
    setFilter,
    pageSize,
    setPageSize,
    tab,
    setTab,
    busy || indexPending || filtering,
    content,
    error,
  )
  const { visible, slots } = useMemo(() => {
    if (scanFilter) return { visible: filtering ? [] : filtered.items }
    if (!filter || gridSearch) return { visible: rows }
    // Imported repeats can reference the very same object. Remember their original slots.
    const query = filter.toLowerCase()
    const slots = page === 'list' ? [] : null
    const visible = rows.filter((t, i) => {
      if (!matchesFilter(resolve(t), query)) return false
      slots?.push(i)
      return true
    })
    return { visible, slots }
  }, [page, rows, filter, gridSearch, settings.originals, choices, db.tracks, custom, localIndex, filtered, scanFilter, filtering])
  const heading = page === 'shared' ? sharedList?.title : tr(titles[page]) || details?.title || route.title
  const isQueue = page === 'queue'
  const { playable, positions } = useMemo(() => {
    if (!sharedList?.missing.size) return { playable: visible }
    const playable = []
    const positions = visible.map((t) => sharedList.missing.has(t) ? -1 : playable.push(t) - 1)
    return { playable, positions }
  }, [visible, sharedList])
  const playingSlot = useMemo(
    () => ['list', 'shared', 'playlist', 'queue'].includes(page) ? activeSlot(playable, p.queue, p.index) : null,
    [page, playable, p.queue, p.index],
  )
  const artistTarget = (item) => catalogRoute(item, 'artist', localIndex)
  const albumTarget = (item) => catalogRoute(item, 'album', localIndex)
  function openArtist(t) {
    const target = artistTarget(t)
    if (target) go(target)
  }
  function openAlbum(t) {
    const target = albumTarget(t)
    if (target) go(target)
  }
  function TrackRows({ items, numbered = false, context = items, offset = 0 }) {
    return (
      <TrackWindow items={items} control={trackWindow}>
        {(raw, i, layout) => {
          const position = positions?.[i] ?? i + offset
          if (position === -1) return (
            <div {...layout} key={i + '-' + raw.id} data-track={raw.id} className="track">
              <Icon title={tr("Нет доступа к записи")} icon={Info}
                onClick={() => notice("Добавьте свою копию файла в медиатеку. Доступ к облаку автора не передаётся.")} />
              <div className="names grow"><strong className="title">{raw.title}</strong><small>{raw.artist}</small></div>
              <small>{tr("Нет доступа")}</small>
            </div>
          )
          const t = resolve(raw)
          const current = playingSlot === null ? t.id === p.active?.id : position === playingSlot
          function start() {
            if (current) p.toggle()
            else p.play(context, position)
          }
          function openMenu() {
            show({ kind: 'track', item: raw, index: slots?.[i] ?? i, entries: page === 'list' ? rows : null })
          }
          return (
            <div
              {...layout}
              key={i + '-' + t.id}
              data-track={raw.id}
              className={'track ' + (current ? 'selected' : '')}
              onDoubleClick={(e) => {
                if (!e.target.closest('button')) start()
              }}
              onContextMenu={(e) => {
                e.preventDefault()
                openMenu()
              }}
            >
              {numbered && <span className="rank">{i + 1 + offset}</span>}
              {page === 'localAlbum' && (t.trackNumber || t.discNumber) && (
                <small className="rank" style={{ width: '5ch' }}>
                  {t.discNumber ? t.discNumber + '·' : ''}
                  {t.trackNumber || '–'}
                </small>
              )}
              <button className="artButton" aria-label={tr("Слушать ") + t.title} onClick={start}>
                <Cover item={t} size={page === 'home' ? albumSize() : 100} />
                <span className={current ? 'show' : ''}>
                  {current && p.playing ? <AudioLines /> : <Play fill="currentColor" />}
                </span>
              </button>
              <div className="names grow">
                <button className="title" onClick={start}>
                  {t.title}
                  {t.explicit && <sup> E</sup>}
                  {t.changed && <Sparkles size={13} />}
                </button>
                <button disabled={!artistTarget(t)} onClick={() => openArtist(t)}>
                  {t.artist}
                </button>
              </div>
              {page === 'history' && (
                <small>
                  {t.source} · {new Date(t.at).toLocaleDateString(uiLocale())}
                </small>
              )}
              {isQueue && (
                <>
                  <Icon title={tr("Выше")} icon={ArrowUp} disabled={!i} onClick={() => p.editQueue(i, i - 1)} />
                  <Icon
                    title={tr("Ниже")}
                    icon={ArrowDown}
                    disabled={i === context.length - 1}
                    onClick={() => p.editQueue(i, i + 1)}
                  />
                  <Icon title={tr("Убрать")} icon={X} disabled={current} onClick={() => p.editQueue(i, null)} />
                </>
              )}
              <Icon
                title={liked(t) ? tr("Убрать лайк") : tr("Нравится")}
                icon={Heart}
                filled={liked(t)}
                active={liked(t)}
                onClick={() => like(raw)}
              />
              <small className="time">{clock(t.seconds)}</small>
              <Icon
                title={tr("Ещё")}
                icon={Ellipsis}
                onClick={openMenu}
              />
            </div>
          )
        }}
      </TrackWindow>
    )
  }
  function Grid({ items }) {
    return (
      <div className="gridArt">
        {items.map((t, i) => (
          <button key={i} onClick={() => go(t)}>
            <Cover item={t} size={albumSize()} />
            <strong>{t.title}</strong>
            <small>
              {isLocalPage(t.kind)
                ? [t.artist, t.year, tr('На устройстве'), t.count].filter(Boolean).join(' · ')
                : t.kind === 'list'
                  ? tr(t.shared ? 'Общий' : 'Личный') + ' · ' + t.tracks.length
                  : t.count != null
                    ? tr("Треков · ") + t.count
                    : t.artist || t.year}
            </small>
          </button>
        ))}
      </div>
    )
  }
  const homeAlbums = unique(
    chart
      .filter((t) => t.albumId)
      .map((t) => ({
        id: t.albumId,
        kind: 'album',
        title: t.album,
        artist: t.artist,
        cover: t.cover,
      })),
  )

  const accountName = account?.name || profile.name
  const reload = () => {
    setRetry((n) => n + 1)
    refreshChart()
  }
  const playRows = () => p.play(playable)
  function openMix() {
    show({
      kind: 'timed',
      sources: [
        ...(page !== 'home' ? [{ title: tr('Открытая подборка'), rows: playable }] : []),
        { title: tr('Чарт и любимые'), rows: [...favorites, ...chart] },
        { title: tr('Мне нравится'), rows: favorites },
        { title: tr('Мои файлы'), rows: files },
        ...lists.map((l) => ({ title: l.title, rows: l.tracks })),
      ],
    })
  }
  function chooseStart(source) {
    setWelcome('dismissed')
    if (!source) return
    focusStart.current = true
    go(source === 'files' ? 'files' : { kind: 'settings', tab: 'account' })
  }
  useLayoutEffect(() => {
    if (!focusStart.current) return
    focusStart.current = false
    main.current?.querySelector('[data-start-action]')?.focus()
  }, [page, welcome])
  function home() {
    return (
      <Home
        localIndex={localIndex}
        source={tagged.source}
        change={change}
        layout={surface}
        editing={drawer === 'home'}
        welcome={welcome}
        chooseStart={chooseStart}
        albums={homeAlbums}
        focus={() => setFocus(true)}
        {...{
          customize,
          p,
          account,
          files,
          lists,
          chart,
          chartError,
          reload,
          go,
          importFiles,
          login,
          experience,
          show,
          openMix,
          startWave,
          movement,
          settings,
          Cover,
          TrackRows,
        }}
      />
    )
  }
  const sharedGrid = profile.shared.length > 0 && (
    <section className="publicLists">
      <h2>{tr("Открыли для вас")}</h2>
      {profile.shared.map((list) => (
        <button
          key={list.owner + '-' + list.id}
          className="field"
          onClick={() => go({ kind: 'shared', title: list.title, owner: list.owner, id: list.id })}
        >
          <Cover item={list} />
          <div className="names grow">
            <strong>{list.title}</strong>
            <small>
              {list.by}{tr(" · Треков ")}{list.tracks.length}
            </small>
          </div>
          <ChevronRight />
        </button>
      ))}
    </section>
  )
  function libraryView() {
    return (
      <>
        <div className="section">
          <h1>{tr("Медиатека")}</h1>
          <Button icon={FolderPlus} onClick={importFiles}>{tr("Добавить файлы")}</Button>
        </div>
        <Tabs
          label={tr("В медиатеке")}
          value={libTab}
          values={['Списки', 'Треки', 'Артисты', 'Альбомы']}
          onChange={setLibTab}
        />
        {libTab === 'Списки' ? (
          <>
            <div className="libraryShortcuts">
              {[
                ['likes', Heart, favorites.length],
                ['lists', ListMusic, lists.length + cloud.playlists.length],
                ['files', FolderOpen, files.length],
                ['history', History, p.history.length],
              ].map(([key, I, count]) => (
                <button key={key} onClick={() => go(key)}>
                  <I />
                  <span className="grow">{tr(titles[key])}</span>
                  <small>{count}</small>
                  <ChevronRight />
                </button>
              ))}
            </div>
            {sharedGrid}
            <div className="section">
              <h2>{tr("Мои плейлисты")}</h2>
              <Icon title={tr("Новый плейлист")} icon={Plus} onClick={() => create()} />
            </div>
            {lists.length ? (
              Grid({ items: lists })
            ) : (
              <Button onClick={() => create()} icon={Plus}>{tr("Создать плейлист")}</Button>
            )}
          </>
        ) : libTab === 'Треки' ? (
          <>
            <h2>{tr("Все треки · ")}{library.length}</h2>
            {TrackRows({ items: library })}
          </>
        ) : (
          <>
            <div className="section">
              <h2>{libTab} · {libraryCards.length}</h2>
              {libTab === 'Альбомы' && libraryCards.length > 1 && (
                <select
                  aria-label={tr("Сортировка альбомов")}
                  value={albumOrder}
                  onChange={(e) => setAlbumOrder(e.target.value)}
                >
                  <option value="title">{tr("По названию")}</option>
                  <option value="artist">{tr("По исполнителю")}</option>
                  <option value="year">{tr("Сначала новые")}</option>
                </select>
              )}
            </div>
            {Grid({ items: libraryCards.slice(0, pageSize) })}
            {libraryCards.length > pageSize && (
              <Button onClick={() => setPageSize((n) => n + 100)}>{tr("Показать ещё")}</Button>
            )}
          </>
        )}
        {libTab !== 'Списки' && !(libTab === 'Треки' ? library : libraryCards).length && (
          <div className="empty">{tr("В этом разделе пока нет записей")}</div>
        )}
      </>
    )
  }

  function settingsPage() {
    return (
      <Preferences
        {...{ tab: section, settings, p, change, notice, go, integration, stems, analysis }}
        lookView={<SilverSettings {...{ settings, change }} />}
        accountView={
          <>
            <h3>{tr("Профиль · ")}{profile.name}</h3>
            <div className="hrow actions">
              <Button icon={Users} onClick={() => show({ kind: 'people' })}>{tr("Профили")}</Button>
              <Button icon={ArrowDownToLine} onClick={() => show({ kind: 'transfer' })}>{tr("Перенос из nosociety")}</Button>
            </div>
            <p>{tr("Профили этого пользователя Windows видят общие файлы на ПК. Загружать запись в облако может только её владелец.")}</p>
            {!account && <p>{tr("Для Яндекс Музыки нужен Яндекс ID. Вход откроет отдельный профиль. Вернуться к локальному профилю можно после выхода из Яндекса.")}</p>}
            <div className="field">
              <span className="hrow">
                <Avatar account={account} />
                <span>
                  {service}
                  {account && ' · ' + account.name}
                  {account?.offline && tr(" · без сети")}
                </span>
              </span>
              {account?.offline && <Button onClick={login}>{tr("Войти по коду")}</Button>}
              {account ? (
                <Button icon={LogOut} onClick={() => call('logout').catch(failed)}>{tr("Выйти")}</Button>
              ) : (
                <Button data-start-action="" icon={UserRound} onClick={login}>{tr("Войти по коду")}</Button>
              )}
            </div>
            <CloudPanel cloud={personal} />
          </>
        }
        quality={
          <>
            <label className="field">{tr("Качество Яндекс Музыки")}<select
                aria-label={tr("Качество Яндекс Музыки")}
                value={settings.quality}
                onChange={(e) => change({ quality: e.target.value === 'best' ? 'best' : +e.target.value })}
              >
                <option value="best">{tr("Лучшее доступное · FLAC")}</option>
                <option value="128">{tr("128 кбит/с")}</option>
                <option value="192">{tr("192 кбит/с")}</option>
                <option value="320">{tr("320 кбит/с")}</option>
              </select>
            </label>
            <small className="muted">{tr("Качество меняется со следующей записи. Нажмите на формат под исполнителем, чтобы узнать подробности. ")}{settings.originals && tr("Свои файлы и подмены имеют приоритет.")}
            </small>
          </>
        }
        speed={
          <>
            <label className="field">{tr("Скорость")}<select
                aria-label={tr("Скорость")}
                value={settings.rate}
                onChange={(e) => change({ rate: +e.target.value })}
              >
                {[0.5, 0.75, 1, 1.25, 1.5, 1.75, 2].map((n) => (
                  <option key={n} value={n}>
                    {n}×
                  </option>
                ))}
              </select>
            </label>
          </>
        }
        cacheView={
          <>
            <div className="field">{tr("Медиатека · ")}{profile.name}
              <Button onClick={() => show({ kind: 'backups' })}>{tr("Резервные копии")}</Button>
            </div>
            <div className="field">{tr("Кэш версий · ")}{Math.round(cache / 1048576)}{tr(" МБ")}<Button
                onClick={async () => {
                  await call('clearCache')
                  setCache(await call('cacheSize'))
                }}
              >{tr("Очистить")}</Button>
            </div>
          </>
        }
      />
    )
  }
  function body() {
    const shared = {
      open: (kind) => show({ kind }),
      karaoke: route.karaoke,
      p,
      go,
      account,
      settings,
      change,
      notice,
      stems,
      integration,
      now,
      motion,
      library,
      formats,
      scan,
      scanRows,
      stop: () => {
        scanKey.current++
        setScan(null)
      },
      rules,
      setRules,
      save: (title, tracks) => go(saveList(title, tracks)),
      renderRows: (items) => TrackRows({ items }),
    }

    if (page === 'smart') return <SmartList {...shared} />
    if (page === 'stats') return <Stats {...shared} show={show} />
    if (page === 'tools') return <LibraryTools {...shared} />
    if (page === 'live') return <LiveView {...shared} />
    if (page === 'home') return home()
    if (page === 'library') return libraryView()
    if (page === 'browse')
      return (
        <>
          <div className="section">
            <h1>{tr("Поиск")}</h1>
            <Button onClick={() => search.current.focus()} icon={Search}>{tr("Ввести запрос")}</Button>
          </div>
          <div className="searchOptions">
            <Tabs label={tr("Источник")} values={['Все', 'На устройстве', 'Яндекс']} value={source} onChange={chooseSource} />
          </div>
          {localOnly && <p className="muted">{tr("Поисковый запрос остаётся на этом компьютере.")}</p>}
          {source !== 'Яндекс' && files.length > 0 && (
            <>
              <h2>{tr("На устройстве")}</h2>
              {TrackRows({ items: files.slice(0, 5), context: files })}
            </>
          )}
          {!localOnly && <>
          <h2>{tr("Альбомы из чарта")}</h2>
          {homeAlbums.length ? (
            Grid({ items: homeAlbums.slice(0, 10) })
          ) : (
            <div className="empty">
              {chartError ? <button onClick={reload}>{tr("Повторить загрузку")}</button> : tr("Загружаю альбомы…")}
            </div>
          )}
          </>}
        </>
      )
    if (page === 'settings') return settingsPage()
    if (localPage && !localDetails)
      return (
        <div className="empty">{tr("После изменения медиатеки эта страница недоступна.")}<Button onClick={() => go('library')}>{tr("К медиатеке")}</Button>
        </div>
      )
    if (busy && !localPage && page !== 'search')
      return (
        <div className="empty">
          <LoaderCircle className="spin" />{tr("Загрузка…")}</div>
      )
    if (error && !localPage && page !== 'search')
      return (
        <div className="empty">
          {trStatus(error)}
          <Button onClick={reload}>{tr("Повторить")}</Button>
        </div>
      )
    if (page === 'lists')
      return (
        <>
          <div className="section">
            <h1>{tr("Плейлисты")}</h1>
            <Button primary icon={Plus} onClick={() => create()}>{tr("Создать")}</Button>
          </div>
          <div className="hrow">
            <Button onClick={() => go('smart')}>{tr("Умные плейлисты")}</Button>
            <Button onClick={() => go('tools')}>{tr("Качество и дубли")}</Button>
          </div>
          <div className="section">
            <h2>
              {service} {account && !listBusy && <small>{cloud.playlists.length}</small>}
            </h2>
            {account ? (
              <Icon
                title={tr("Обновить плейлисты")}
                icon={RefreshCw}
                disabled={listBusy}
                onClick={() => setRetry((n) => n + 1)}
              />
            ) : (
              <Button onClick={login}>{tr("Войти")}</Button>
            )}
          </div>
          {listError && <p role="alert">{trStatus(listError)}</p>}
          {listBusy && <p role="status">{tr("Загрузка плейлистов…")}</p>}
          {account && !listBusy && !listError && !cloud.playlists.length && (
            <p className="muted">{tr("У этого аккаунта пока нет плейлистов.")}</p>
          )}
          {sharedGrid}
          <div className="cloudGrid">{Grid({ items: cloud.playlists })}</div>
          <div className="section">
            <h2>{tr("На компьютере ")}<small>{lists.length}</small>
            </h2>
          </div>
          <PlaylistFiles {...{ files, lists, saveList, notice }} />
          <div className="hrow actions folders">
            <select aria-label={tr("Папка")} value={folder} onChange={(e) => chooseFolder(e.target.value)}>
              <option value="">{tr("Все папки")}</option>
              {folders.map((f) => (
                <option key={f}>{f}</option>
              ))}
            </select>
            <Button
              icon={Plus}
              onClick={() => {
                setModalText('')
                show({ kind: 'folder' })
              }}
            >{tr("Папка")}</Button>
            {folder && (
              <Button
                onClick={() => {
                  storeFolders(folders.filter((f) => f !== folder))
                  setLists(lists.map((l) => (l.folder === folder ? { ...l, folder: '' } : l)))
                  chooseFolder('')
                }}
              >{tr("Расформировать")}</Button>
            )}
          </div>
          {lists.length ? (
            Grid({ items: lists.filter((l) => !folder || l.folder === folder) })
          ) : (
            <p className="muted">{tr("Создайте плейлист из своих файлов и треков из каталога.")}</p>
          )}
        </>
      )
    if (page === 'versions')
      return (
        <>
          <div className="section">
            <h1>{tr("Оригиналы")}</h1>
            <Button
              icon={RefreshCw}
              onClick={() =>
                call('refresh')
                  .then(() => {
                    setVersionsOffline(false)
                    notice(tr("База обновлена"))
                  })
                  .catch(failed)
              }
            >{tr("Обновить")}</Button>
          </div>
          {versionsOffline && (
            <p role="status" className="muted">{tr("Обновить список не удалось. Доступны последние сохранённые версии.")}</p>
          )}
          <div className="panel settings">
            <Switch
              label={tr("Подмены · ") + db.count.toLocaleString(uiLocale()) + tr(" записей")}
              value={settings.originals}
              onChange={(originals) => change({ originals })}
            />
          </div>
          {!!rows.length && (
            <>
              <h2>{tr("Мои подмены")}</h2>
              {TrackRows({ items: rows })}
            </>
          )}
          {!!Object.keys(albums).length && (
            <>
              <h2>{tr("Мои альбомы")}</h2>
              {Grid({ items: Object.values(albums) })}
            </>
          )}
          {settings.originals && (
            <>
              <div className="section">
                <h2>{tr("Восстановленные альбомы")}</h2>
              </div>
              {Grid({ items: restored })}
            </>
          )}
        </>
      )
    return (
      <>
        <div className="section heading">
          {details?.cover && <Cover item={details} size={400} />}
          <div className="grow">
            <h1>
              {heading}
              {details?.verified && <CheckCircle2 size={22} />}
            </h1>
            {details?.artist && (
              artistTarget(details) ? (
                <button className="link" onClick={() => openArtist(details)}>
                  {details.artist} {details.year}
                </button>
              ) : (
                <span>{details.artist} {details.year}</span>
              )
            )}
            {localPage && <div className="muted">{tr("Треков на устройстве · ")}{rows.length}</div>}
          </div>
          {page === 'files' && (
            <Button data-start-action="" icon={FolderOpen} onClick={importFiles}>{tr("Добавить файлы")}</Button>
          )}
          {page === 'likes' &&
            (!account ? (
              <Button onClick={login}>{tr("Войти в Яндекс")}</Button>
            ) : (
              <Icon
                title={tr("Обновить любимые треки")}
                icon={RefreshCw}
                disabled={libraryBusy}
                onClick={() => setRetry((n) => n + 1)}
              />
            ))}
          {page === 'history' && !!rows.length && (
            <Icon icon={Trash2} title={tr("Очистить историю")} onClick={() => show({ kind: 'clear' })} />
          )}
          {page === 'shared' && sharedList && (
            <Button icon={Copy} disabled={!sharedList.available.length}
              onClick={() => go(saveList(sharedList.title, sharedList.available))}>
              {sharedList.missing.size ? tr("Скопировать доступные") : tr("Сохранить копию")}
            </Button>
          )}
          {page === 'list' && localList && (
            <>
              <Icon
                icon={Pin}
                filled={localList.pinned}
                title={localList.pinned ? tr("Открепить") : tr("Закрепить")}
                onClick={() =>
                  setLists((all) => all.map((l) => (l.id === route.id ? { ...l, pinned: !l.pinned } : l)))
                }
              />
              <Icon
                icon={localList.shared ? Users : Share2}
                title={tr("Доступ к плейлисту")}
                onClick={() => show({ kind: 'share', item: localList })}
              />
            </>
          )}
          {page === 'list' && (
            <Icon
              icon={Pencil}
              title={tr("Изменить плейлист")}
              onClick={() => show({ kind: 'listEdit', item: localList })}
            />
          )}
          {page === 'list' && (
            <Icon icon={Trash2} title={tr("Удалить плейлист")} onClick={() => show({ kind: 'delete' })} />
          )}
        </div>
        {page === 'files' && (
          <FolderTools
            scan={libraryScan}
            owner={profile.name}
            health={() => show({ kind: 'health' })}
            reindex={files.length ? () => show({ kind: 'reindex' }) : null}
          />
        )}
        {page === 'shared' && (
          <p className="muted">
            {sharedList
              ? tr("Автор · ") + sharedList.by + tr(" · Только прослушивание и копирование")
              : tr("Доступ закрыт")}
            {!!sharedList?.missing.size && (
              <span role="status"> {tr("Недоступные записи пропускаются при прослушивании и копировании · ")}
                {sharedList.tracks.length - sharedList.available.length}
              </span>
            )}
          </p>
        )}
        {page === 'list' && localList && (
          <label className="field">{tr("Папка")}<select
              value={localList.folder || ''}
              onChange={(e) =>
                setLists(lists.map((l) => (l === localList ? { ...l, folder: e.target.value } : l)))
              }
            >
              <option value="">{tr("Без папки")}</option>
              {folders.map((f) => (
                <option key={f}>{f}</option>
              ))}
            </select>
          </label>
        )}
        {page === 'artist' && details && (
          <button
            className="quickLink"
            onClick={() =>
              experience.setFollow((old) => {
                const out = { ...old }
                if (out[route.id]) delete out[route.id]
                else out[route.id] = { title: details.title, known: (details.albums || []).map((x) => x.id) }
                return out
              })
            }
          >
            {experience.follow[route.id] ? tr("Не следить за релизами") : tr("Следить за релизами")}
          </button>
        )}
        {page === 'history' && (
          <p className="muted">{tr("Прослушано ")}{p.counts.played}{tr(" · Подменено ")}{p.counts.replaced}{tr(" · Ошибок ")}{p.counts.failed}
          </p>
        )}
        {page === 'search' && (
          <div className="searchOptions">
            <Tabs
              label={tr("Источник")}
              values={['Все', 'На устройстве', 'Яндекс']}
              value={source}
              onChange={chooseSource}
            />
            {busy && source !== 'На устройстве' && <span role="status">{tr("Ищу в каталоге…")}</span>}
            {error && source !== 'На устройстве' && (
              <div role="alert" className="hrow">{tr("Каталог недоступен. Локальные файлы доступны без сети.")}<Button onClick={() => retrySearch((v) => v + 1)}>{tr("Повторить")}</Button>
              </div>
            )}
            <Tabs
              label={tr("Что искать")}
              values={localOnly ? localSearchTabs : Object.keys(searchKeys)}
              value={searchTab}
              onChange={setTab}
            />
            {source !== 'На устройстве' && (
              <div className="hrow">
                <Icon
                  title={tr("Предыдущая страница")}
                  icon={ChevronLeft}
                  disabled={!route.number}
                  onClick={() => go({ ...route, searchTab: tab, number: route.number - 1 })}
                />
                <span>{route.number + 1}</span>
                <Icon
                  title={tr("Следующая страница")}
                  icon={ChevronRight}
                  disabled={!found.length || busy}
                  onClick={() => go({ ...route, searchTab: tab, number: route.number + 1 })}
                />
              </div>
            )}
            {suggestion && (
              <Button onClick={() => runSearch(suggestion)}>{tr("Искать «")}{suggestion}{tr("» на устройстве")}</Button>
            )}
            {!visible.length &&
              !busy &&
              (filter || searchTab !== 'Треки' || route.number > 0) && (
                <Button
                  onClick={() => {
                    setFilter('')
                    setTab('Треки')
                    if (route.number) runSearch(route.text)
                  }}
                >{tr("Сбросить фильтры")}</Button>
              )}
          </div>
        )}
        {gridSearch ? (
          results.length ? (
            Grid({ items: results.slice(0, pageSize) })
          ) : (
            <div className="empty">{tr("Ничего не найдено")}</div>
          )
        ) : (
          <>
            {!!rows.length && (
              <div className="actions hrow">
                <Button primary icon={Play} disabled={!playable.length} onClick={playRows}>{tr("Слушать")}</Button>
                <Icon icon={Shuffle} title={tr("Перемешать")} disabled={!playable.length} onClick={() => p.play(shuffleRows(playable))} />
                {!isQueue && <Icon icon={Timer} title={tr("Микс на время")} onClick={openMix} />}
                {['list', 'likes', 'album', 'playlist'].includes(page) && (
                  <Icon title={tr("Собрать без цензуры")} icon={Star} onClick={() => versionsList(heading, rows)} />
                )}
                {page === 'album' && (
                  <Icon
                    title={tr("Подменить альбом")}
                    icon={Pencil}
                    onClick={() => show({ kind: 'albumEdit', item: details })}
                  />
                )}
                {page === 'list' && (
                  <Icon
                    title={tr("Сохранить в Яндекс Музыке")}
                    icon={CloudUpload}
                    onClick={() => {
                      if (!account) login()
                      else show({ kind: 'upload' })
                    }}
                  />
                )}
                {isQueue && (
                  <button
                    className="link"
                    onClick={() => {
                      p.keepCurrent()
                    }}
                  >{tr("Оставить текущий")}</button>
                )}
                {!isQueue && (rows.length > 8 || filter) && (
                  <input
                    className="filter"
                    placeholder={tr("Фильтр")}
                    value={filter}
                    onChange={(e) => setFilter(e.target.value)}
                  />
                )}
              </div>
            )}
            {page === 'likes' && likesError && (
              <div role="alert" className="hrow">
                {trStatus(likesError)}
                <Button onClick={reload}>{tr("Повторить")}</Button>
              </div>
            )}
            {visible.length ? (
              TrackRows({ items: visible, context: playable, numbered: page === 'chart' })
            ) : (
              <div className="empty">
                {libraryBusy && page === 'likes'
                  ? tr("Загрузка…")
                  : page === 'search' || filter
                    ? filtering || indexPending || (busy && source !== 'На устройстве')
                      ? tr("Ищу музыку…")
                      : tr("Ничего не найдено")
                    : page === 'files'
                      ? libraryScan.job
                        ? ''
                        : tr("Добавьте аудиофайлы или папку с музыкой.")
                      : page === 'likes'
                        ? tr("Отметьте трек сердцем, чтобы сохранить его здесь.")
                        : page === 'queue'
                          ? tr("Выберите трек, чтобы начать слушать.")
                          : page === 'history'
                            ? tr("Здесь появятся прослушанные треки.")
                            : tr("Пока нет треков")}
              </div>
            )}
          </>
        )}
        {gridSearch && visible.length > pageSize && (
          <Button onClick={() => setPageSize((n) => n + 100)}>{tr("Показать ещё")}</Button>
        )}
        {(page === 'artist' || page === 'localArtist') && (
          <>
            {!!details?.albums?.length && (
              <>
                <h2>{tr("Альбомы")}</h2>
                {Grid({ items: details.albums })}
              </>
            )}
            {!!details?.artists?.length && (
              <>
                <h2>{tr("Похожие исполнители")}</h2>
                {Grid({ items: details.artists })}
              </>
            )}
            {details?.bio && (
              <>
                <h2>{tr("Об исполнителе")}</h2>
                <p>{details.bio}</p>
              </>
            )}
          </>
        )}
      </>
    )
  }
  function modalBody() {
    const kind = modal.kind,
      item = modal.item,
      t = resolve(item)
    const wrap = (title, children, wide = false) => (
      <Modal title={title} close={close} wide={wide}>
        {children}
        {toast && <p className="muted">{toast}</p>}
      </Modal>
    )
    if (kind === 'backups') return <Backups name={profile.name} close={close} />
    if (kind === 'reindex') return <ReindexTags {...{ files, replaceFiles, close, notice }} />
    if (kind === 'health')
      return wrap(
        tr("Проверка медиатеки"),
        <LibraryHealth
          files={tagged.files}
          source={tagged.source}
          close={close}
          saveTags={async (preview) => {
            await commitTags(tagged.save(preview))
            return () => commitTags(fileTags)
          }}
          rules={fileRules}
          saveRules={async (next) => {
            replaceRules(next)
            writer.put({ fileRules: next })
            await writer.flush()
          }}
          editTrack={async (id, patch) => {
            setFiles((all) => all.map((t) => (t.id === id ? { ...t, ...patch } : t)))
            await writer.flush()
          }}
          play={(track, rows) => p.play(rows.map(tagged.source), rows.indexOf(track))}
        />,
        true,
      )
    if (kind === 'people')
      return (
        <Profiles {...{ profile, close, login }} transfer={() => show({ kind: 'transfer' })} fail={failed} />
      )
    if (kind === 'transfer')
      return (
        <Transfer
          {...{ profile, files }}
          queue={p.queue}
          profiles={() => show({ kind: 'people' })}
          close={() => {
            setProfile((prev) => ({ ...prev, deferred: true }))
            close()
          }}
        />
      )
    if (kind === 'share')
      return (
        <Sharing
          list={item}
          cloudOnly={cloudOnly}
          close={close}
          toggle={() => {
            setLists((all) => all.map((l) => (l.id === item.id ? { ...l, shared: !l.shared } : l)))
            close()
            notice(item.shared ? 'Доступ закрыт' : 'Плейлист доступен на этом компьютере')
          }}
        />
      )
    if (kind === 'folder')
      return wrap(
        tr("Новая папка"),
        <form
          onSubmit={(e) => {
            e.preventDefault()
            const title = modalText.trim()
            if (title) {
              storeFolders([...new Set([...folders, title])])
              chooseFolder(title)
              close()
            }
          }}
        >
          <input
            autoFocus
            required
            maxLength={70}
            placeholder={tr("Название папки")}
            value={modalText}
            onChange={(e) => setModalText(e.target.value)}
          />
          <Button primary type="submit">{tr("Создать")}</Button>
        </form>,
      )
    if (kind === 'listen')
      return wrap(
        tr("Управление треком"),
        <>
          <Tools {...{ p, analysis }} />
          <div className="actions hrow">
            <Button onClick={() => configure('vocal')}>{tr("Вокал")}</Button>
            <Button onClick={() => configure('fx')}>{tr("Эффекты")}</Button>
            <Button onClick={experience.toggleOverlay}>
              {experience.overlay ? tr("Убрать текст") : tr("Текст поверх окон")}
            </Button>
          </div>
        </>,
        true,
      )
    if (kind === 'versions')
      return wrap(
        tr("Версия трека"),
        <>
          <Versions
            track={item}
            patch={custom[item.id]}
            entry={db.tracks[item.id]}
            selected={choices[item.id]}
            choose={(value) => {
              setChoices((s) => ({ ...s, [item.id]: value }))
              close()
              notice(tr("Версия выбрана"))
            }}
          />
          <Compare
            track={item}
            patch={custom[item.id]}
            entry={db.tracks[item.id]}
            {...{ p, settings }}
            save={(variant, other, offset) => {
              const patch =
                variant === 'custom'
                  ? {
                      file: other.file,
                      filename: other.filename || other.title,
                      seconds: other.seconds,
                      format: other.format,
                      replayGain: other.replayGain,
                      lyrics: other.lyrics,
                    }
                  : {}
              setCustom((s) => ({ ...s, [item.id]: { ...s[item.id], ...patch, compareOffset: offset } }))
              setChoices((s) => ({ ...s, [item.id]: variant }))
              close()
              notice(tr("Версия выбрана"))
            }}
          />
        </>,
      )
    if (kind === 'replay')
      return wrap('Replay', <Replay journal={p.journal} initial={modal} />, true)
    if (kind === 'sense')
      return wrap(
        'Sense',
        <Sense
          {...{ p, files, likedIds, settings, change, profile, close, go }}
          analyses={analysis.known}
          preset={modal.preset}
          save={(title, rows) => go(saveList(title, rows))}
        />,
        true,
      )
    if (kind === 'timed')
      return wrap(
        tr("Микс на время"),
        <Mix
          sources={modal.sources}
          history={p.history}
          settings={settings}
          analyses={analysis.known}
          play={(rows, goal) => {
            close()
            p.playMix(rows, goal)
          }}
          save={(title, rows) => go(saveList(title, rows))}
        />,
      )
    if (kind === 'sleep') return wrap(tr("Таймер сна"), <Sleep player={p} close={close} />)
    if (kind === 'sound')
      return wrap(
        tr("Информация о звуке"),
        <>
          <SignalPath {...{ p, settings, integration }} />
          <div className="hrow">
            <Button icon={SlidersVertical} onClick={() => show({ kind: 'eq' })}>{tr("Эквалайзер")}</Button>
            <Button icon={Settings2} onClick={() => configure('audio')}>{tr("Качество")}</Button>
          </div>
        </>,
      )
    if (kind === 'eq') return wrap(tr("Эквалайзер"), <Equalizer player={p} />, true)
    if (kind === 'lyrics')
      return wrap(
        tr("Текст песни"),
        now ? (
          <>
            <div className="actions hrow">
              <Button onClick={experience.toggleOverlay}>
                {experience.overlay ? tr("Убрать текст") : tr("Текст поверх окон")}
              </Button>
              <Button onClick={() => configure('vocal')}>{tr("Вокал")}</Button>
            </div>
            <Lyrics track={now} elapsed={p.elapsed} seek={p.seek} />
          </>
        ) : null,
      )
    if (kind === 'mix')
      return wrap(
        tr("Подборка"),
        <div className="menu">
          <button onClick={() => show({ kind: 'sense' })}>
            <AudioLines />{tr("Sense · из своих файлов")}</button>
          <input
            placeholder={tr("Опишите музыку или настроение")}
            value={mood}
            onChange={(e) => setMood(e.target.value)}
          />
          <button
            disabled={finding || !mood.trim()}
            onClick={async () => {
              const current = p.watchSelection()
              setFinding(true)
              try {
                const tracks = await discover(call, mood, p.journal, settings.noRepeat)
                if (!tracks.length) return notice(tr("Попробуйте другой запрос или сократите срок без повторов"))
                if (current()) {
                  close()
                  p.play(tracks, 0, true)
                }
              } catch (e) {
                failed(e)
              } finally {
                setFinding(false)
              }
            }}
          >
            <Search />
            {finding ? tr("Подбираю…") : tr("Собрать по описанию")}
          </button>
          <label className="field">{tr("Без повторов")}<select value={settings.noRepeat || 0} onChange={(e) => change({ noRepeat: +e.target.value })}>
              <option value="0">{tr("Выкл.")}</option>
              <option value="1">{tr("Сутки")}</option>
              <option value="7">{tr("Неделя")}</option>
              <option value="30">{tr("Месяц")}</option>
            </select>
          </label>
          <button
            onClick={() => {
              close()
              startWave()
            }}
          >
            <Radio /> {account ? tr("Моя волна") : tr("На основе чарта")}
          </button>
          {favorites.length > 0 && (
            <button
              onClick={() => {
                close()
                p.play(shuffleRows(favorites), 0, true)
              }}
            >
              <Heart />{tr(" Из любимых")}</button>
          )}
          {now && !now.file && (
            <button
              onClick={() => {
                close()
                startWave(now)
              }}
            >
              <AudioLines />{tr(" Похожие на «")}{now.title}{tr('»')}
            </button>
          )}
          {!account && (
            <button onClick={login}>
              <UserRound />{tr("Войти для персональной подборки")}</button>
          )}
        </div>,
      )
    if (kind === 'login')
      return wrap(
        tr("noctlume · Вход через Яндекс"),
        code?.error ? (
          <>
            <p role="alert">{trStatus(code.error)}</p>
            <Button onClick={login}>{tr("Новый код")}</Button>
          </>
        ) : code ? (
          <div className="auth">
            <p>{tr("Скопируйте код, откройте ya.ru/device и подтвердите вход в нужный аккаунт Яндекса. Затем вернитесь в плеер.")}</p>
            <CopyCode key={code.code} value={code.code} />
            <Button primary onClick={() => call('open', 'login').catch(failed)}>{tr("Открыть Яндекс")}</Button>
            <small>{tr("Никому не сообщайте код. Вводите его только на странице Яндекса.")}</small>
            <small role="status">{tr("Ожидание подтверждения…")}</small>
            <Button onClick={login}>{tr("Новый код")}</Button>
          </div>
        ) : (
          <p role="status">{tr("Запрашиваю код…")}</p>
        ),
      )
    if (kind === 'dj')
      return wrap(
        tr("Диджей"),
        <form
          onSubmit={async (e) => {
            e.preventDefault()
            if (!modalText.trim()) return
            try {
              const result = { tracks: await discover(call, modalText, p.journal, settings.noRepeat) }
              if (!result.tracks.length) return notice(tr("Попробуйте другой запрос"))
              const mix = shuffleRows(result.tracks)
              close()
              if (settings.voice && window.speechSynthesis) {
                const speech = new SpeechSynthesisUtterance(
                  tr('Начнём с ') + mix[0].artist + ' — ' + mix[0].title,
                )
                speech.lang = uiLocale()
                speechSynthesis.cancel()
                speechSynthesis.speak(speech)
              }
              p.play(mix, 0, true)
            } catch (e) {
              failed(e)
            }
          }}
        >
          <input
            placeholder={tr("Жанр, артист или настроение")}
            required
            autoFocus
            value={modalText}
            onChange={(e) => setModalText(e.target.value)}
          />
          <div className="hrow">
            {['Джаз', 'Инди', 'Хип-хоп', 'Электроника'].map((v) => (
              <button type="button" key={v} onClick={() => setModalText(tr(v))}>
                {tr(v)}
              </button>
            ))}
          </div>
          <Switch
            label={tr("Автосведение по ритму")}
            value={settings.autoDJ}
            onChange={(autoDJ) => change({ autoDJ })}
          />
          <Switch
            label={tr("Голосовое вступление")}
            value={settings.voice}
            onChange={(voice) => change({ voice })}
          />
          <Button primary type="submit" icon={Play}>{tr("Включить подборку")}</Button>
          <button
            type="button"
            onClick={() => {
              close()
              startWave()
            }}
          >{tr("Выбрать за меня")}</button>
        </form>,
      )
    if (kind === 'create')
      return wrap(
        tr("Новый плейлист"),
        <form
          onSubmit={(e) => {
            e.preventDefault()
            if (modalText.trim()) go(saveList(modalText.trim(), item ? [item] : []))
          }}
        >
          <input
            autoFocus
            required
            placeholder={tr("Название")}
            value={modalText}
            onChange={(e) => setModalText(e.target.value)}
          />
          <Button primary type="submit">{tr("Создать")}</Button>
        </form>,
      )
    if (kind === 'delete' || kind === 'clear')
      return wrap(
        kind === 'delete' ? tr('Удалить «') + heading + tr('»?') : tr('Очистить историю?'),
        <Button
          onClick={() => {
            if (kind === 'delete') {
              setLists((l) => l.filter((x) => x.id !== route.id))
              go('lists')
            } else {
              p.clearHistory()
              change({ senseLast: null })
              close()
            }
          }}
        >{tr("Подтвердить")}</Button>,
      )
    if (kind === 'upload') {
      const eligible = rows.map(resolve).filter((t) => t.file || t.audio || t.albumId)
      const uploads = eligible.filter((t) => t.file || t.audio).length
      return wrap(
        tr("Сохранить в Яндекс Музыке"),
        <>
          <p>{tr("В приватный плейлист «")}{heading}{tr("» попадут ")}{eligible.length}{tr(" из ")}{rows.length}{tr(" треков. Аудиофайлов для загрузки в ваш аккаунт — ")}{uploads}.
          </p>
          <Button
            disabled={!eligible.length || !!progress}
            onClick={() =>
              call('upload', heading, eligible)
                .then(({ added, skipped }) => {
                  close()
                  notice(tr('Добавлено ') + added + tr(' · Пропущено ') + skipped)
                  setRetry((n) => n + 1)
                })
                .catch(failed)
            }
          >
            {trStatus(progress) || tr("Создать плейлист")}
          </Button>
        </>,
      )
    }
    if (kind === 'listEdit')
      return wrap(
        tr("Изменить плейлист"),
        <Editor
          item={item}
          isAlbum
          notice={notice}
          save={(v) => {
            setLists((l) => l.map((list) => (list.id === v.id ? v : list)))
            close()
          }}
          reset={close}
        />,
      )
    if (kind === 'edit' || kind === 'albumEdit') {
      const isAlbum = kind === 'albumEdit'
      const update = isAlbum ? setAlbums : setCustom
      return wrap(
        tr(isAlbum ? 'Подменить альбом' : 'Подменить трек'),
        <Editor
          item={isAlbum ? item : t}
          isAlbum={isAlbum}
          notice={notice}
          save={(v) => {
            update((prev) => ({ ...prev, [item.id]: v }))
            change({ originals: true })
            close()
            notice(tr("Подмена сохранена"))
          }}
          reset={() => {
            update((prev) => {
              const obj = { ...prev }
              delete obj[item.id]
              return obj
            })
            close()
          }}
        />,
      )
    }
    if (kind === 'add')
      return wrap(
        tr("Добавить в плейлист"),
        <div className="menu">
          <button onClick={() => create(item)}>
            <Plus />{tr("Новый плейлист")}</button>
          {lists.map((l) => (
            <button key={l.id} onClick={() => addTo(l, item)}>
              <ListMusic />
              {l.title}
            </button>
          ))}
        </div>,
      )
    return wrap(
      t.title,
      <div className="menu">
        <button
          onClick={() => {
            p.enqueue(item)
            close()
            notice(tr("Добавлено в очередь"))
          }}
        >
          <ListEnd />{tr("В очередь")}</button>
        <button
          onClick={() => {
            p.enqueue(item, true)
            close()
            notice(tr("Трек будет следующим"))
          }}
        >
          <ListPlus />{tr("Играть следующим")}</button>
        <button onClick={() => show({ kind: 'add', item })}>
          <ListMusic />{tr("В плейлист")}</button>
        {albumTarget(t) && (
          <button onClick={() => openAlbum(t)}>
            <Disc3 />{tr("К альбому")}</button>
        )}
        {artistTarget(t) && (
          <button onClick={() => openArtist(t)}>
            <UserRound />{tr("К исполнителю")}</button>
        )}
        {!t.file && (
          <button
            onClick={() => {
              close()
              startWave(t)
            }}
          >
            <Radio />{tr("Похожие треки")}</button>
        )}
        <button onClick={() => show({ kind: 'versions', item })}>
          <Disc3 />{tr("Версия трека")}</button>
        <button onClick={() => show({ kind: 'edit', item })}>
          <Pencil />{tr("Подменить")}</button>
        {page === 'list' && modal.entries === rows && rows[modal.index] === item && (
          <button
            onClick={() => {
              saveList(
                heading,
                rows.filter((_, i) => i !== modal.index),
                details,
              )
              close()
            }}
          >
            <Trash2 />{tr("Убрать из плейлиста")}</button>
        )}
        {page === 'files' && (
          <button
            disabled={libraryScan.busy}
            onClick={() => {
              setFiles((f) => f.filter((x) => x.id !== t.id))
              close()
            }}
          >
            <Trash2 />{tr("Убрать из медиатеки")}</button>
        )}
      </div>,
    )
  }
  const titlebar = (
    <div className="bar">
      <div className="brand">
        <WindowButtons />
        <strong>noctlume</strong>
      </div>
      <div className="hrow arrows">
        <Icon title={tr("Назад")} icon={ChevronLeft} onClick={back} disabled={stack.length < 2 && !focus} />
        <Icon title={tr("Вперёд")} icon={ChevronRight} onClick={forward} disabled={!future.length} />
      </div>
      <form
        data-glass-host=""
        className="search"
        onSubmit={(e) => {
          e.preventDefault()
          runSearch()
        }}
      >
        <Lens />
        <Search />
        <input
          ref={search}
          aria-label={tr("Поиск музыки")}
          onKeyDown={(e) => {
            if (e.key === 'ArrowDown' && page === 'search') {
              e.preventDefault()
              if (trackWindow.current) trackWindow.current.first()
              else main.current?.querySelector('.track .artButton,.gridArt button')?.focus()
            }
          }}
          placeholder={tr("Поиск музыки")}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        {query ? (
          <Icon
            title={tr("Очистить")}
            icon={X}
            onClick={() => {
              setQuery('')
              if (page === 'search') go('browse')
              search.current.focus()
            }}
            type="button"
          />
        ) : (
          <kbd>Ctrl K</kbd>
        )}
      </form>
      <div className="spacer" />
      <button className="quickLink" onClick={() => go({ kind: 'live', karaoke: true })}>
        <Mic2 />{tr("Караоке")}</button>
      <Icon title={tr("Качество и дубли")} icon={ScanLine} onClick={() => go('tools')} />
      <Icon title={tr("Статистика")} icon={History} onClick={() => go('stats')} />
      <Icon title={tr("Визуализатор")} icon={Disc3} onClick={() => go('live')} />
    </div>
  )
  const sidebar =
    page === 'settings' ? (
      <SettingsRail
        tab={section}
        select={(tab) => {
          setStack((old) => [...old.slice(0, -1), { kind: 'settings', tab }])
          setFocus(false)
        }}
        back={back}
      />
    ) : (
      <aside className="panel">
        <nav aria-label={tr("Медиатека")}>
          <GlassTabs
            className="libraryTabs"
            rail
            staticLens={reduced || settings.solid}
            aria-label={tr("Раздел")}
            orientation="vertical"
            size="lg"
            options={navigation}
            value={
              focus ? null : page === 'search' ? 'browse' : nav.some(([key]) => key === page) ? page : null
            }
            onValueChange={go}
          />
        </nav>
        <div className="section playlists">
          <small>{tr("Плейлисты")}</small>
          <Icon title={tr("Создать плейлист")} icon={Plus} onClick={() => create()} />
        </div>
        <nav className="saved">
          {[...lists.filter((l) => l.pinned), ...lists.filter((l) => !l.pinned), ...cloud.playlists].map(
            (l, i) => (
              <button
                key={l.kind + ':' + l.id + ':' + i}
                aria-label={l.title}
                title={l.title}
                onClick={() => go(l)}
              >
                <Cover item={l} />
                <span className="truncate">{l.title}</span>
                {l.pinned && <Pin size={13} />}
                {l.shared && <Users size={13} />}
              </button>
            ),
          )}
          {!lists.length && !cloud.playlists.length && (
            <button title={tr("Новый плейлист")} onClick={() => create()}>
              <Plus />{tr("Создать плейлист")}</button>
          )}
        </nav>
        <div className="bottom">
          <button
            aria-label={tr("Настройки")}
            title={tr("Настройки")}
            className={page === 'settings' ? 'on' : ''}
            onClick={() => go('settings')}
          >
            <Settings2 />{tr("Настройки")}</button>
          <button className="profile" aria-label={tr("Сменить профиль")} onClick={() => show({ kind: 'people' })}>
            <Avatar account={account} />
            <div className="names grow">
              <strong>{accountName}</strong>
              <small>{account ? service : tr("Локальный профиль")}</small>
            </div>
            <ChevronRight />
          </button>
        </div>
      </aside>
    )
  useLayoutEffect(() => {
    if (mini || !beforeIsland.current) return
    const saved = beforeIsland.current
    beforeIsland.current = null
    const restoreView = () => {
      if (saved.route === route && main.current) main.current.scrollTop = saved.top
      document.querySelector('[data-mini-button]')?.focus({ preventScroll: true })
    }
    restoreView()
    // The mini event and the native resize can reach WebView2 in either order.
    if (!document.querySelector('[data-mini-button]')?.getClientRects().length) {
      window.addEventListener('resize', restoreView, { once: true })
      return () => window.removeEventListener('resize', restoreView)
    }
  }, [mini, route])
  const player = mini ? (
    <Island {...{ p, Cover, optics, notice }} motion={motion && settings.eco === false} />
  ) : (
    <footer className="panel">
      <div className="currentTrack hrow">
        <button
          className="artButton"
          aria-label={tr("Открыть трек")}
          disabled={!now}
          onClick={() => setFocus(!focus)}
        >
          <Cover item={now} />
        </button>
        <div className="names grow">
          <button className="title" onClick={() => now && setFocus(!focus)}>
            {now?.title || 'noctlume'}
          </button>
          <button onClick={() => openArtist(now)}>{now?.artist || service}</button>
          {!!p.tag && (
            <button
              className="sourceInfo"
              title={p.tag}
              aria-label={tr("Информация о звуке")}
              onClick={() => show({ kind: 'sound' })}
            >
              {p.tag}
              {analysis.info ? ' · ' + (analysis.info.bpm || '—') + ' BPM · ' + note(analysis.info.key) : ''}
            </button>
          )}
        </div>
        {now && (
          <Icon icon={AudioLines} title={tr("Инструменты трека")} onClick={() => show({ kind: 'listen' })} />
        )}
        {now && (
          <Icon
            title={tr("Лайк")}
            icon={Heart}
            active={liked(now)}
            filled={liked(now)}
            onClick={() => like(p.active ? p.queue[p.index] : chart[0])}
          />
        )}
      </div>
      <div className="centerPlayer">
        <div className="hrow controls">
          <Icon
            title={tr("Перемешать очередь")}
            icon={Shuffle}
            active={p.shuffle}
            onClick={() => p.setShuffle(!p.shuffle)}
          />
          <Icon title={tr("Предыдущий")} icon={SkipBack} filled onClick={() => p.step(-1)} />
          <button
            data-glass-host=""
            className="mainPlay"
            aria-label={p.playing ? tr("Пауза") : tr("Играть")}
            disabled={!now}
            onClick={p.toggle}
          >
            <GlassLayer material="tinted" pulse={motion && settings.eco === false && p.playing ? 1 : 0} />
            {p.loading ? (
              <LoaderCircle className="spin" />
            ) : p.playing ? (
              <Pause fill="currentColor" />
            ) : (
              <Play fill="currentColor" />
            )}
          </button>
          <Icon data-next-track="" title={tr("Следующий")} icon={SkipForward} filled onClick={() => p.step()} />
          <Icon
            title={tr("Повтор")}
            icon={p.repeat === 2 ? Repeat1 : Repeat}
            active={!!p.repeat}
            onClick={() => p.setRepeat((p.repeat + 1) % 3)}
          />
        </div>
        <div className="progress hrow">
          <button title={tr("Управление треком")} onClick={() => show({ kind: 'listen' })}>
            {p.loop.b ? 'A–B' : clock(p.elapsed)}
          </button>
          <div className={'waveSeek ' + (settings.waveform && analysis.info ? 'peaks' : '')}>
            {settings.waveform && analysis.info && (
              <svg viewBox="0 0 220 100" preserveAspectRatio="none">
                <path
                  stroke="currentColor"
                  d={analysis.info.peaks
                    .map((v, i) => 'M' + i + ' ' + (50 - v * 0.45) + 'v' + Math.max(1, v * 0.9))
                    .join('')}
                />
              </svg>
            )}
            <input
              type="range"
              disabled={!p.duration || p.loading}
              aria-label={tr("Позиция")}
              min="0"
              max={p.duration || now?.seconds || 1}
              step=".1"
              value={p.elapsed}
              onChange={(e) => p.seek(+e.target.value)}
              style={{ '--fill': (p.elapsed / (p.duration || 1)) * 100 + '%' }}
            />
          </div>
          <small>{clock(p.duration || now?.seconds)}</small>
        </div>
      </div>
      <FooterTools
        {...{ p, now, drawer, inspect, show, configure }}
        onMini={() => call('window', 'mini').catch(failed)}
      />
    </footer>
  )
  return (
    <div
      data-palette={settings.silver || 'graphite'}
      style={{
        '--silver-light':
          ((settings.silver === 'black' ? 0.15 : settings.silver === 'silver' ? 0.46 : 0.33) *
            (settings.glass ?? 50)) /
          50,
        '--silver-shine': 0.018 + 0.00105 * (settings.glass ?? 50),
      }}
      data-panel={(!mini && page !== 'live' && drawer) || undefined}
      data-solid={settings.solid || undefined}
      data-still={!movement || undefined}
      className={mini ? 'shell mini' : page === 'live' ? 'shell theater' : 'shell'}
    >
      <Fabric motion={movement && !settings.solid && !mini && page !== 'live'} eco={settings.eco !== false} />
      <Ambience enabled={settings.tint !== false} cover={now?.cover} />
      <Surface motion={motion && !settings.solid} />
      {!mini && (
        <>
          {page !== 'live' && titlebar}
          {page !== 'live' && sidebar}
          <main ref={main} onFocusCapture={focusIn} key={page + focus + (page === 'settings' ? section : '')}>
            {focus && now ? (
              <ListeningRoom
                {...{ p, now, settings, change, motion, Cover, stems, configure }}
                close={() => setFocus(false)}
              />
            ) : (
              <PagePills value={nav.some(([key]) => key === page && key !== 'home')}>{body()}</PagePills>
            )}
          </main>
          {page !== 'live' && drawer && (
            <Inspector
              view={drawer}
              close={() => inspect(drawer)}
              focus={() => {
                setFocus(true)
                setDrawer('')
              }}
              {...{ p, resolve, Cover, settings, change, experience, configure, show }}
              custom={
                <Customize
                  value={surface}
                  change={setDraft}
                  save={saveLayout}
                  cancel={() => inspect('home')}
                />
              }
            />
          )}
        </>
      )}
      {player}
      {!mini && page !== 'live' && (
        <nav aria-label={tr("Быстрый доступ")} className="touchNav panel">
          {nav.slice(0, 3).map(([key, I]) => (
            <button
              key={key}
              aria-current={
                (page === key || (page === 'search' && key === 'browse')) && !focus ? 'page' : undefined
              }
              onClick={() => go(key)}
            >
              <I />
              {tr(titles[key])}
            </button>
          ))}
          <button aria-current={page === 'settings' ? 'page' : undefined} onClick={() => go('settings')}>
            <Settings2 />{tr("Настройки")}</button>
        </nav>
      )}
      {!mini && modal && modalBody()}
      <ServiceStatus offline={libraryScan.offline} />
      {(toast || progress) && !modal && !libraryScan.offline && (
        <div role="status" className="toast">
          {trStatus(progress) || toast}
        </div>
      )}
    </div>
  )
}
const root = createRoot(document.getElementById('root'))
let closing = false
let switching = false
function reloadProfile() {
  if (switching || closing) return
  switching = true
  // The host keeps the original database epoch until the next profileOpen.
  // Take the playback checkpoint before unmounting, then leave only the writer
  // alive to retry its pending batch. Never reopen the signed-out interface.
  const pending = transition()
  flushSync(() => root.render(<div className="libraryStatus" role="status">{tr('Сохранение…')}</div>))
  pending.catch(() => {
    switching = false
    root.render(
      <div className="libraryStatus" role="alert">
        <strong>{tr('Не удалось сохранить изменения профиля')}</strong>
        <p>{tr('Проверьте свободное место и доступ к папке профиля. Повторите сохранение, чтобы продолжить.')}</p>
        <Button primary onClick={reloadProfile}>{tr('Повторить сохранение')}</Button>
      </div>,
    )
  })
}
window.music.events(async (event) => {
  if (event !== 'request-close' || closing || switching) return
  closing = true
  window.dispatchEvent(new Event('checkpoint'))
  try {
    await writer.flush()
  } catch {
    closing = false
    await call('showSaveError')
    root.render(
      <div className="empty" role="alert">{tr("Данные не сохранены. Освободите место и повторите сохранение.")}<Button onClick={() => call('window', 'close')}>{tr("Повторить и выйти")}</Button>
        <Button onClick={() => call('exitAfterSave')}>{tr("Выйти без сохранения")}</Button>
      </div>,
    )
    return
  }
  await call('exitAfterSave')
})
async function retryStartupService() {
  let dispose, timer
  const ready = new Promise((resolve) => {
    // Each retry can spend 6s in backoff and 15s on the service handshake.
    // Only the supervisor can say that all attempts have been exhausted.
    const watch = () => {
      clearTimeout(timer)
      timer = setTimeout(() => resolve('timeout'), 30000)
    }
    dispose = window.music.events((event, data) => {
      if (event === 'service-ready') resolve('ready')
      if (event === 'service-down') {
        if (data.retrying) watch()
        else resolve('stopped')
      }
    })
    watch()
  })
  try {
    if (!(await call('serviceRetry'))) return
    const state = await ready
    if (state === 'timeout') throw Error('Служба пока не ответила. Подождите немного и нажмите «Повторить».')
    if (state === 'stopped')
      throw Error('Не удалось запустить фоновую службу. Закройте плеер и выполните восстановление через MSI.')
  } finally {
    clearTimeout(timer)
    dispose()
  }
}
function RecoveryHelp() {
  const [unavailable, setUnavailable] = useState(false)
  return (
    <details className="recoveryHelp">
      <summary>{tr('Как сохранить медиатеку')}</summary>
      <p>{tr('Проверьте свободное место и доступ к папке профиля. Перед восстановлением закройте плеер и скопируйте всю папку v6 в безопасное место.')}</p>
      <code>%LOCALAPPDATA%\nosociety-music\profile\v6</code>
      <p>{tr('Вложенная папка backups содержит сохранённые копии, если вы их создавали. Не заменяйте ими файлы вручную. Восстановление MSI меняет только программу.')}</p>
      <Button onClick={async () => {
        setUnavailable(false)
        try { await call('showProfileFolder') } catch { setUnavailable(true) }
      }}>{tr('Открыть папку профиля')}</Button>
      {unavailable && <p role="status">{tr('Не удалось открыть папку профиля.')}</p>}
    </details>
  )
}
let starting = false
async function start(retry = false) {
  if (starting) return
  starting = true
  const loading = setTimeout(
    () =>
      root.render(
        <div className="libraryStatus" role="status">
          <img src="/icon.png" alt="" width="68" height="68" />
          <strong>noctlume</strong>
          <p>{tr("Открываем медиатеку…")}</p>
        </div>,
      ),
    450,
  )
  try {
    if (retry) await retryStartupService()
    const warning = await initialize()
    selectLanguage(storedValue('settings', {}).language)
    root.render(<App warning={warning} />)
  } catch (e) {
    root.render(
      <div className="libraryStatus" role="alert">
        <strong>{tr("Не удалось открыть медиатеку")}</strong>
        <p>{trStatus(e.message)}</p>
        <div className="hrow">
          <Button onClick={() => start(true)}>{tr("Повторить")}</Button>
          <Button onClick={() => call('exitAfterSave')}>{tr("Закрыть")}</Button>
        </div>
        <RecoveryHelp />
      </div>,
    )
  } finally {
    clearTimeout(loading)
    starting = false
  }
}
start()
