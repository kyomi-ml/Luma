import { tr, uiLocale } from './uiText.mjs'
import { lazy, Suspense, useState, useRef, useEffect, useLayoutEffect, useMemo } from 'react'
import { flushSync } from 'react-dom'
import { Cloud, RefreshCw, Play, Download, Pause, SkipBack, SkipForward } from 'lucide-react'
import { Button, IconButton, Switch } from './panels'
import { call, clock } from './player'
import { writer } from './storage.mjs'
import './cloud.css'
import { Choice } from './Choice'
import { followedLists, offlineSelection, quotaMiB, reviewUploads, uploadPlan } from './offlinePlan.mjs'
import { offlineText as offlineLabel } from './offlineText.mjs'
import { TransferQueue, FollowLists } from './OfflineControls'

const FriendCircle = lazy(() => import('./FriendCircle.jsx'))
const rpc = (op, data = {}) => call('cloud', { op, ...data })
const toTrack = (t) => ({
  id: 'personal-' + t.id,
  file: 'cloud-' + t.id,
  digest: t.id,
  title: t.title,
  artist: t.artist,
  seconds: t.seconds,
  format: 'Личное облако',
})
const asTrack = (t) => (t.fileId ? toTrack({ ...t, id: t.fileId }) : t)
function pack(t, available, owned, yandex) {
  const row = {
    id: String(t.id),
    title: t.title || 'Без названия',
    artist: t.artist || '',
    seconds: t.seconds || 0,
  }
  if (!t.file) return row
  if (owned.has(t.file) && yandex.has(t.digest)) return { ...row, id: yandex.get(t.digest) }
  if (!available.has(t.digest) || (!owned.has(t.file) && t.file !== 'cloud-' + t.digest))
    throw Error(
      'Чтобы передать список, загрузите свои записи в Яндекс Музыку или уберите недоступные файлы.',
    )
  return { ...row, fileId: t.digest }
}

export function usePersonalCloud({ account, p, files, settings, change, lists, setLists, saveList, notice, reloadProfile, refreshCatalog }) {
  const [info, setInfo] = useState(null)
  const [remote, setRemote] = useState([])
  const [local, setLocal] = useState([])
  const [copies, setCopies] = useState([])
  const [snapshot, setSnapshot] = useState(null)
  const [connected, setConnected] = useState(false)
  const [busy, progress] = useState('')
  const [problem, warn] = useState('')
  const [auth, setAuth] = useState(null)
  const [ready, setReady] = useState(false)
  const [deviceId, setDeviceId] = useState('')
  const [syncLists, setSyncLists] = useState(false)
  const [syncQueue, setSyncQueue] = useState(false)
  const [queueResult, rememberQueueResult] = useState(null)
  const selectedQueue = useRef(null)
  const playingQueue = useRef(null)
  const retryQueue = useRef(null)
  const [listReport, setListReport] = useState('')
  const [fileReport, setFileReport] = useState('')
  const [uploadQueue,setUploadQueue] = useState(null)
  const [offlineReport,setOfflineReport] = useState('')
  const changingConsent = useRef(false)
  const activeProfile = useRef(null)
  activeProfile.current = account?.uid
  const activeLists = useRef(lists)
  activeLists.current = lists
  const task = useRef(null)
  const library = useRef(files)
  useLayoutEffect(() => {
    if (files === library.current) return
    library.current = files
    const review = reviewUploads(files)
    task.current?.reviewUpload?.(review)
    setUploadQueue(review)
  }, [files])
  const player = useRef(p)
  player.current = p
  // The old consent applied to a different destination.
  const auto = settings.yandexFilesAuto === true
  const receive = settings.personalRemote === true
  const follow = settings.personalList || ''
  const followed=useMemo(()=>followedLists(settings),[settings.personalList,settings.personalLists])
  const quota=quotaMiB(settings)
  const paused = !!account?.offline || !!settings.privateMode
  const queuePaused = paused || !!p.privateTrack
  // An acknowledgement belongs to one queue and transport state. A passive
  // effect resets after the first commit, which otherwise leaves the old
  // success visible alongside an already paused or repositioned player.
  const queueView = useMemo(() => ({}), [
    ready, connected, deviceId, account?.uid, syncQueue, queuePaused, p.playId, p.playing,
    p.loading, p.queue, p.index, p.seekId, p.playing ? null : p.elapsed,
  ])
  const queueReport = queueResult?.view === queueView ? queueResult : null
  function setQueueReport(report) {
    rememberQueueResult(report && { ...report, view: queueView })
  }
  const blocked = useRef(queuePaused)
  blocked.current = queuePaused
  const stop = () => {
    if (task.current) task.current.cancelled = true
    rpc('cancel').catch(() => {})
  }
  async function run(label, fn, automatic = false) {
    if (task.current) return
    const action = (task.current = { cancelled: false, automatic })
    progress(label)
    warn('')
    try {
      const completed = await fn(action)
      if (completed !== false && !action.cancelled && !automatic && fn !== continueQueue)
        notice((action.yandex ? tr('Яндекс Музыка') + ' · ' : tr('Облако · ')) + tr(label) + tr(' — готово'))
    } catch (e) {
      if (action.cancelled) return
      if (action.queue === 'write') setQueueReport({ status: 'failed' })
      warn(e.message)
      try {
        const status = await rpc('status')
        if (!action.cancelled) applyStatus(status)
      } catch {}
    } finally {
      if (task.current === action) {
        task.current = null
        progress('')
      }
    }
  }
  function applyStatus(status) {
    if (activeProfile.current !== account?.uid) return
    setConnected(status.connected)
    setDeviceId(status.deviceId || '')
    setSyncLists(status.playlistEnabled === true)
    setSyncQueue(status.queueEnabled === true)
    setRemote(status.cached || [])
    setLocal(status.local)
  }
  async function refresh() {
    const me = await rpc('info')
    const [media, state, backups] = await Promise.all([rpc('files'), rpc('state'), rpc('copies')])
    const status = await rpc('status')
    if (activeProfile.current !== account?.uid || status.deviceId !== me.deviceId)
      throw Error('Профиль изменился. Обновите облако.')
    setInfo(me)
    setSnapshot(state)
    setCopies(backups.backups)
    applyStatus(status)
    return { files: media.files, state }
  }
  async function toggleConsent(type, enabled) {
    if (changingConsent.current) return
    changingConsent.current = true
    if (!enabled && task.current?.automatic) stop()
    try {
      await rpc(type, { enabled, deviceId })
      if (activeProfile.current !== account?.uid) return
      if (type === 'queueConsent') {
        setSyncQueue(enabled)
        setQueueReport(null)
      } else {
        setSyncLists(enabled)
        setListReport('')
      }
      warn('')
    } catch (error) {
      warn(error.message)
    } finally {
      changingConsent.current = false
    }
  }
  async function exchange(job) {
    await writer.flush()
    if (job.cancelled) return
    progress('Обмен плейлистами')
    const result = await rpc('syncPlaylists', { deviceId })
    if (job.cancelled || activeProfile.current !== account?.uid) return
    const { incoming, snapshot, skipped, sent, conflicts } = result
    setSnapshot(snapshot)
    if (activeLists.current !== lists) return
    if (incoming.length) {
      const additions = incoming.map((list) => ({
        ...list,
        kind: 'list',
        folder: '',
        pinned: false,
        shared: false,
        tracks: list.tracks.map(asTrack),
      }))
      setLists((current) => (current === lists ? [...additions, ...current] : current))
    }
    const time = new Date().toLocaleTimeString(uiLocale(), { hour: '2-digit', minute: '2-digit' })
    setListReport(
      time +
        tr(' · отправлено ') +
        sent +
        tr(' · получено ') +
        incoming.length +
        (conflicts ? tr(' · версий с совпадающими названиями или ключами ') + conflicts : '') +
        (skipped ? tr(' · пропущено ') + skipped + tr('. Проверьте владельцев, загрузку файлов и названия.') : ''),
    )
  }
  async function prepareUpload(job) {
    job.transfer = true
    job.yandex = true
    await writer.flush()
    if (job.cancelled) return
    const { files: existing, uncertain } = await rpc('files', { destination: 'yandex', automatic: job.automatic })
    if (job.cancelled) return
    const known = new Set(existing.map((t) => t.id))
    const records = job.automatic ? files.filter((t) => !known.has(t.digest)) : files
    const keys = [...new Set(records.map((t) => t.file).filter(Boolean))]
    const sizes = []
    for (let i = 0; i < keys.length; i += 100000) {
      const result = await rpc('owned', { sizes: true, keys: keys.slice(i, i + 100000) })
      if (job.cancelled) return
      for (const item of result) sizes.push(item)
    }
    let plan = uploadPlan(records, sizes, existing, job.automatic)
    if (uncertain) plan.uncertain = uncertain
    if (files !== library.current) plan = reviewUploads(library.current)(plan)
    if (job.automatic) return plan
    if (activeProfile.current === account?.uid) {
      setFileReport('')
      setUploadQueue(plan)
    }
    return false
  }
  async function upload(job, only) {
    job.transfer = true
    job.yandex = true
    let plan = job.automatic ? await prepareUpload(job) : uploadQueue
    if (!plan || job.cancelled) return
    const rows = only ? plan.pending.filter((t) => t.key === only) : plan.pending
    const complete = new Set()
    let retained = null
    let sending = null
    job.reviewUpload = (review) => {
      const revised = review(plan, complete)
      if (revised === plan) return
      plan = revised
      retained = new Set(plan.pending)
      if (sending && !retained.has(sending)) {
        rpc('cancel', { uploadKey: sending.key }).catch(() => {})
        sending = null
      }
    }
    if (files !== library.current) job.reviewUpload(reviewUploads(library.current))
    let known = new Set()
    if (!job.automatic) {
      await writer.flush()
      if (job.cancelled) return
      const { files: existing } = await rpc('files', { destination: 'yandex' })
      known = new Set(existing.map((t) => t.id))
    }
    let checked = 0,
      sent = 0,
      failed = 0
    const issues = new Set(plan.issues)
    let failure = ''
    for (const t of rows) {
      if (job.cancelled || activeProfile.current !== account?.uid) break
      if (retained && !retained.has(t)) continue
      checked++
      if (known.has(t.digest)) {
        complete.add(t.key)
        issues.delete(t.key)
        continue
      }
      progress(tr('Отправка · проверено ') + checked + ' / ' + rows.length + tr(' · отправлено ') + sent)
      try {
        sending = t
        const { id } = await rpc('upload', {
          ...t, destination: 'yandex', automatic: job.automatic,
          retryUnconfirmed: !job.automatic && (!!plan.uncertain || issues.has(t.key) || plan.started === true),
        })
        known.add(id)
        complete.add(t.key)
        issues.delete(t.key)
        sent++
      } catch (e) {
        if (job.cancelled) break
        if (retained && !retained.has(t)) continue
        issues.add(t.key)
        failure = tr(e.message)
        if (++failed >= 3) break
      } finally {
        sending = null
      }
    }
    job.reviewUpload = null
    if (activeProfile.current !== account?.uid) return
    const pending = plan.pending.filter((t) => !complete.has(t.key))
    const bytes = pending.reduce((sum, t) => sum + t.expectedSize, 0)
    const retry = pending.filter((t) => issues.has(t.key)).map((t) => t.key)
    if (!job.automatic)
      setUploadQueue(pending.length ? { ...plan, pending, bytes, issues: retry, started: true } : null)
    setFileReport(
      tr('Мои файлы · проверено ') +
        checked +
        ' / ' +
        rows.length +
        tr(' · отправлено ') +
        sent +
        (plan.excluded.reindex ? tr(' · требуется пересканировать ') + plan.excluded.reindex : '') +
        (plan.excluded.changedFile ? ' · ' + offlineLabel('changedFile') + ' · ' + plan.excluded.changedFile : '') +
        (retry.length ? tr(' · ошибок ') + retry.length : '') +
        (job.cancelled ? ' · ' + offlineLabel('stopped') : ''),
    )
    if (sent) refreshCatalog?.()
    if (job.cancelled) return
    if (failure && retry.length) throw Error(tr('Не всё отправлено. ') + failure)
    if (retry.length || plan.excluded.changedFile) return false
  }
  async function download(rows, job, selection) {
    job.transfer = true
    const ids = new Set((await rpc('status')).local)
    const batch = crypto.randomUUID()
    let count = 0,
      downloaded = 0,
      limited = 0,
      lastUpdate = 0
    for (const t of rows) {
      if (job.cancelled) break
      count++
      if (ids.has(t.id) || t.localOnly) continue
      progress(tr('На устройство · ') + count + ' / ' + rows.length)
      const reply = await rpc('download', { id: t.id, type: t.type, size: t.size, quotaMiB: quota, batch })
      if (reply?.quota) {
        limited++
        continue
      }
      if (reply?.id !== t.id) throw Error(offlineLabel('reportError'))
      ids.add(t.id)
      downloaded++
      if (!job.cancelled && activeProfile.current === account?.uid && Date.now() - lastUpdate > 400) {
        setLocal([...ids])
        lastUpdate = Date.now()
      }
    }
    if (downloaded && activeProfile.current === account?.uid) setLocal([...ids])
    if (job.cancelled || activeProfile.current !== account?.uid) return
    if (selection) {
      setOfflineReport(
        offlineLabel('offlineSummary', downloaded, selection.skipped, selection.removed) +
          (limited ? ' ' + offlineLabel('quotaSkipped', limited) : ''),
      )
    } else if (limited) throw Error(offlineLabel('limitReached'))
  }
  async function updateOffline(job) {
    const update = await refresh()
    if (job.cancelled) return
    const selection = offlineSelection(followed, update.state.data.playlists, update.files)
    await download(selection.rows, job, selection)
  }
  useEffect(() => {
    setReady(false)
    setConnected(false)
    setDeviceId('')
    setSyncLists(false)
    setSyncQueue(false)
    setQueueReport(null)
    selectedQueue.current = null
    playingQueue.current = null
    setInfo(null)
    setSnapshot(null)
    setRemote([])
    setLocal([])
    setCopies([])
    setAuth(null)
    setListReport('')
    setFileReport('')
    setUploadQueue(null)
    setOfflineReport('')
    warn('')
    if (!account?.uid) return
    let live = true
    rpc('status')
      .then(async (status) => {
        if (!live) return
        applyStatus(status)
        if (status.connected && !account.offline) await refresh()
      })
      .catch(() => {
        if (live) warn(tr("Сервер недоступен. Сохранённые записи можно слушать без сети."))
      })
      .finally(() => {
        if (live) setReady(true)
      })
    return () => {
      live = false
      if (task.current) stop()
    }
  }, [account?.uid, account?.offline])
  useEffect(() => {
    if (paused && (task.current?.automatic || task.current?.yandex)) stop()
    if (!ready || paused || (!auto && !(connected && (follow || syncLists)))) return
    let timer
    const synchronize = async () => {
      clearTimeout(timer)
      if (!navigator.onLine) return
      if (task.current || changingConsent.current) {
        timer = setTimeout(synchronize, 3000)
        return
      }
      await run(
        'Обновление файлов и плейлистов',
        async (job) => {
          const failures = []
          const attempt = async (operation) => {
            if (job.cancelled) return
            try {
              await operation()
            } catch (error) {
              failures.push(tr(error.message))
            }
          }
          if (auto && files.length) await attempt(() => upload(job))
          if (connected && syncLists) await attempt(() => exchange(job))
          if (connected && follow) await attempt(()=>updateOffline(job))
          if (failures.length) throw Error([...new Set(failures)].join(' '))
        },
        true,
      )
    }
    timer = setTimeout(synchronize, 2200)
    const repeat = setInterval(synchronize, 300000)
    window.addEventListener('online', synchronize)
    return () => {
      clearTimeout(timer)
      clearInterval(repeat)
      window.removeEventListener('online', synchronize)
    }
  }, [ready, account?.uid, connected, deviceId, auto, files, followed, quota, paused, syncLists, syncLists && lists])
  useEffect(()=>{
    setOfflineReport('')
    if(task.current?.automatic && task.current.transfer) stop()
  },[followed,quota])
  useEffect(() => {
    setQueueReport(null)
    if (!syncQueue || !ready || !connected || queuePaused) {
      playingQueue.current = null
      selectedQueue.current = null
      if (task.current?.queue) stop()
      return
    }
    if (p.loading) return
    if (p.playing) playingQueue.current = p.playId
    const justPaused = !p.playing && playingQueue.current === p.playId
    // Hide the previous acknowledgement immediately, including the debounce
    // window after pausing or seeking. Idle clients can only read offers.
    let sending = p.playing || justPaused
    if (sending) setQueueReport({ status: 'pending' })
    let active = true
    let timer
    const tick = async () => {
      clearTimeout(timer)
      if (!active || blocked.current) return
      if (!navigator.onLine) {
        if (sending) setQueueReport({ status: 'failed' })
        return
      }
      if (task.current || changingConsent.current) {
        timer = setTimeout(tick, 4000)
        return
      }
      if (!sending && document.hidden) return
      await run('Обмен очередью', async (job) => {
        job.queue = sending ? 'write' : 'read'
        if (!sending) {
          // A restarted or idle player can read an offer but never claim the queue.
          const state = await rpc('state')
          if (active && !job.cancelled) setSnapshot(state)
          return
        }
        setQueueReport({ status: 'pending' })
        window.dispatchEvent(new Event('checkpoint'))
        await writer.flush()
        if (!active || job.cancelled || blocked.current) return
        const selected = selectedQueue.current
        const adopt = selected?.queue === p.queue ? selected.revision : undefined
        const result = await rpc('syncQueue', { deviceId, adopt })
        if (!active || job.cancelled || blocked.current) return
        selectedQueue.current = null
        if (!p.playing) sending = false
        setSnapshot(result.snapshot)
        setQueueReport({
          status: result.status,
          time: result.snapshot.data.time,
          at: new Date().toLocaleTimeString(uiLocale()),
        })
      }, true)
    }
    retryQueue.current = tick
    // Debounce rapid skips. A short wait on pause lets the SQLite checkpoint commit.
    timer = setTimeout(tick, justPaused ? 800 : 5000)
    const repeat = setInterval(tick, 90000)
    window.addEventListener('online', tick)
    return () => {
      active = false
      retryQueue.current = null
      clearTimeout(timer)
      clearInterval(repeat)
      window.removeEventListener('online', tick)
      if (task.current?.queue && task.current.automatic) stop()
    }
  }, [queueView])
  useEffect(() => {
    if (!connected || !receive) return
    let live = true
    let timer
    let backoff = 4500
    const check = async () => {
      try {
        const { commands } = await rpc('commands')
        for (const [i, { action }] of commands.entries()) {
          if (!live || activeProfile.current !== account?.uid) return
          const skip = action === 'next' || action === 'previous'
          // Consecutive play/pause requests describe one final intent. Direct
          // output in particular reports its state asynchronously.
          if (!skip && ['play', 'pause'].includes(commands[i + 1]?.action)) continue
          const perform = () => {
            const current = player.current
            if (skip) return current.step(action === 'next' ? 1 : -1)
            const running = current.playing || current.loading
            if ((action === 'play' && !running) || (action === 'pause' && running)) return current.toggle()
          }
          // Publish the new slot/loading state before interpreting the next
          // command. Waiting for the stream here would also delay its Pause.
          if (i + 1 < commands.length) flushSync(() => { void perform() })
          else void perform()
        }
        backoff = 4500
      } catch {
        backoff = Math.min(60000, backoff * 2)
      }
      if (live) timer = setTimeout(check, backoff)
    }
    check()
    return () => {
      live = false
      clearTimeout(timer)
    }
  }, [connected, receive, account?.uid])
  async function continueQueue(job) {
    const current = player.current
    if (!snapshot?.data.queue.length || blocked.current || current.loading) return
    const selected = current.watchSelection()
    const check = () => {
      if (job.cancelled || blocked.current || activeProfile.current !== account?.uid ||
          !selected() || current.queue !== player.current.queue || current.index !== player.current.index)
        throw Error('Выбор изменился. Откройте облачную очередь заново.')
    }
    if (current.queue.length) {
      window.dispatchEvent(new Event('checkpoint'))
      await writer.flush()
      check()
      await call('backupCreate')
      check()
    }
    // The local backup may take time. Verify both the selection and server
    // revision again before touching the local transport.
    const confirmed = await rpc('state', syncQueue ? { confirmQueue: snapshot.revision, deviceId } : {})
    check()
    setSnapshot(confirmed)
    if (confirmed.revision !== snapshot.revision)
      throw Error('Очередь в облаке обновилась. Проверьте трек и позицию ещё раз.')
    const { queue, position, time } = confirmed.data
    const rows = queue.map(asTrack)
    selectedQueue.current = syncQueue ? { queue: rows, revision: confirmed.revision } : null
    setQueueReport(null)
    await current.play(rows, position, false, false, { at: time })
  }
  async function publish(job) {
    if (!snapshot || blocked.current) return
    setQueueReport(null)
    const selected = p.watchSelection()
    const owned = new Set(await rpc('owned'))
    const index = await rpc('files', { destination: 'yandex' })
    const yandex = new Map(index.files.filter((row) => row.accepted && row.track).map((row) => [row.id, row.track]))
    const current = player.current
    if (job.cancelled) return
    if (blocked.current || activeProfile.current !== account?.uid || activeLists.current !== lists ||
        !selected() || current.loading || current.queue !== p.queue ||
        current.index !== p.index || current.playId !== p.playId)
      throw Error('Выбор изменился. Откройте облачную очередь заново.')
    const available = new Set(remote.filter((t) => !t.localOnly).map((t) => t.id))
    const convert = (t) => pack(t, available, owned, yandex)
    const data = {
      playlists: lists.map((l) => ({ id: String(l.id), title: l.title, tracks: l.tracks.map(convert) })),
      queue: current.queue.map(convert),
      position: Math.max(0, current.index),
      time: current.playbackTime(),
    }
    await rpc('save', { revision: snapshot.revision, data })
    if (job.cancelled) return
    selectedQueue.current = null
    await refresh()
  }
  async function confirm(invite) {
    const result = await rpc('poll', { confirm: auth.state !== 'pending', invite: invite.trim() })
    if (result.state === 'ready') {
      setAuth(null)
      setConnected(true)
      await refresh()
    } else if (result.state === 'pending') throw Error('Подтвердите шестизначный код в браузере.')
    else {
      setAuth(result)
      return false
    }
  }
  return {
    account,
    connected,
    info,
    remote,
    local,
    copies,
    snapshot,
    run,
    busy,
    stoppable: task.current?.automatic || task.current?.transfer || busy === 'Передача файлов' || busy === 'На устройство' ||
      busy.startsWith(tr('На устройство · ')) || busy.startsWith(tr('Отправка · проверено ')),
    problem,
    stop() {
      if (task.current?.queue === 'write') setQueueReport({ status: 'failed' })
      stop()
    },
    refresh,
    async remove(id) {
      await rpc('remove', { id })
      const status = await rpc('status')
      setLocal(status.local)
      setRemote(status.cached)
    },
    upload,
    prepareUpload,
    uploadQueue,
    clearUpload:()=>setUploadQueue(null),
    fileReport,
    listReport,
    syncLists,
    syncQueue,
    queueReport,
    retryQueue: () => retryQueue.current?.(),
    queuePaused,
    continueQueue,
    toggleLists: (value) => toggleConsent('playlistConsent', value),
    toggleQueue: (value) => toggleConsent('queueConsent', value),
    paused,
    publish,
    download,
    auto,
    follow,
    followed,
    offlineReport,
    updateOffline,
    receive,
    reloadProfile,
    auth,
    setAuth(next) {
      warn('')
      setAuth(next)
    },
    confirm,
    change,
    saveList,
    p,
  }
}

export function CloudPanel({ cloud: c, circle }) {
  const [friends, openFriends] = useState(false)
  const [name, rename] = useState(() => tr('Мой ПК'))
  const [invite, setInvite] = useState('')
  const [query, filter] = useState('')
  const [limit, more] = useState(25)
  const [confirm, ask] = useState('')
  const [offline, onlyLocal] = useState(false)
  const { account, connected, info, snapshot, change, busy, auth, local } = c
  const cached = new Set(local)
  const rows = c.remote.filter(
    (t) =>
      (!offline || cached.has(t.id)) &&
      (t.artist + ' ' + t.title).toLowerCase().includes(query.toLowerCase()),
  )
  const danger = (key, label, action, disabled = false) => (
    <button
      type="button"
      className="link"
      disabled={!!busy || disabled}
      onClick={() => {
        if (confirm === key) {
          ask('')
          action()
        } else ask(key)
      }}
      onBlur={() => ask('')}
    >
      {confirm === key ? tr("Подтвердить") : tr(label)}
    </button>
  )
  const mutate = (label, op, data) =>
    c.run(label, async () => {
      await rpc(op, data)
      await c.refresh()
    })
  const offer = snapshot?.data.queue[snapshot?.data.position]
  const resume = offer && !c.queuePaused && (
    <div className="queueOffer">
      <strong>{tr('Очередь в облаке')}</strong>
      <span className="truncate" dir="auto">{offer.title} · {offer.artist}</span>
      <small>
        {clock(snapshot.data.time)} · {snapshot.data.position + 1}{tr(' из ')}{snapshot.data.queue.length}
      </small>
      {!!c.p.queue.length && (
        <p>{tr('Перед заменой сохраним локальную копию профиля в настройках хранилища.')}</p>
      )}
      {danger('queue-' + snapshot.revision, 'Продолжить очередь',
        () => c.run('Продолжить очередь', c.continueQueue), c.p.loading)}
    </div>
  )
  return (
    <section className="personalCloud">
      {account && (
        <>
          <h3>{offlineLabel('yandexFiles')}</h3>
          <Switch
            label={offlineLabel('yandexAuto')}
            value={c.auto}
            onChange={(value) => {
              if (!value) c.stop()
              change({ yandexFilesAuto: value })
            }}
          />
          <p>{offlineLabel('yandexDestination')} {offlineLabel('rights')}</p>
          {c.fileReport && <p role="status">{c.fileReport}</p>}
          {c.paused ? <p role="status">{offlineLabel('uploadPaused')}</p> : <TransferQueue cloud={c}/>}
        </>
      )}
      <h3>
        <Cloud size={18} />{tr(" Облако noctlume")}</h3>
      <p>{offlineLabel('legacyCloud')}</p>
      {!account && <small>{tr("Сначала войдите в Яндекс Музыку. Подключить облако можно отдельно, с тем же Яндекс ID.")}</small>}
      {account && !connected && (
        <>
          {!auth ? (
            <>
              <label className="field">{tr("Имя устройства")}<input maxLength={60} value={name} onChange={(e) => rename(e.target.value)} />
              </label>
              <Button
                disabled={!!busy}
                onClick={() =>
                  c.run('Вход через Яндекс', async () => {
                    c.setAuth({ ...(await rpc('start', { name })), state: 'pending' })
                    return false
                  })
                }
              >{tr("Подключить через Яндекс ID")}</Button>
            </>
          ) : (
            <>
              {auth.state === 'pending' ? (
                <p role="status">{tr("В браузере выберите тот же Яндекс ID, что и в плеере. На странице noctlume введите этот код")}{' '}
                  <strong className="pin">{auth.userCode}</strong>
                </p>
              ) : (
                <p>{tr("Подключить профиль «")}{auth.name}{tr("» на этом ПК?")}</p>
              )}
              {auth.state === 'invite' && (
                <>
                <p>{tr("Для первого подключения нужен код приглашения от администратора noctlume. Шестизначный код из предыдущего шага здесь не подойдёт.")}</p>
                <label className="field">{tr("Приглашение")}<input
                    autoComplete="off"
                    type="password"
                    maxLength={128}
                    value={invite}
                    onChange={(e) => setInvite(e.target.value)}
                  />
                </label>
                </>
              )}
              <div className="hrow actions">
                <Button
                  disabled={!!busy || (auth.state === 'invite' && !invite.trim())}
                  onClick={() =>
                    c.run('Проверка входа', async () => {
                      const completed = await c.confirm(invite)
                      setInvite('')
                      return completed
                    })
                  }
                >
                  {auth.state === 'pending' ? tr("Я ввёл код") : tr("Подтвердить")}
                </Button>
                <Button
                  disabled={!!busy}
                  onClick={() => {
                    c.setAuth(null)
                    setInvite('')
                  }}
                >{tr("Отмена")}</Button>
              </div>
            </>
          )}
        </>
      )}
      {c.problem && <p role="alert">{tr(c.problem)}</p>}
      {busy && (
        <div className="field" role="status">
          {tr(busy)}
          {c.stoppable && (
            <button className="link" onClick={c.stop}>{tr("Остановить")}</button>
          )}
        </div>
      )}
      {connected && (
        <>
          <div className="field">
            <span>
              {c.remote.filter((t) => !t.localOnly).length}{tr(" в облаке · ")}{local.length}{tr(" на ПК")}</span>
            <IconButton
              title={tr("Обновить облако")}
              icon={RefreshCw}
              disabled={!!busy}
              onClick={() => c.run('Обновление', c.refresh)}
            />
          </div>
          <Switch
            label={tr("Обмениваться личными плейлистами на этом ПК")}
            value={c.syncLists}
            onChange={c.toggleLists}
          />
          <p>{tr('Личные плейлисты сохраняются отдельными версиями. Загрузите свои записи в Яндекс Музыку до обмена.')}</p>
          <Switch
            label={tr('Передавать очередь и позицию с этого ПК')}
            value={c.syncQueue}
            onChange={c.toggleQueue}
          />
          <p>{tr('Сохраняем очередь во время прослушивания и при паузе. На другом ПК воспроизведение начнётся только после подтверждения.')}</p>
          {c.paused && (c.syncLists || c.follow || c.syncQueue) && (
            <p role="status">{tr("Автоматический обмен приостановлен в приватном режиме и без сети.")}</p>
          )}
          {c.queuePaused && !c.paused && <p>{tr('Для обмена запустите трек вне приватного режима.')}</p>}
          {c.syncQueue && !c.queuePaused && c.queueReport && (
            <p role="status">
              {c.queueReport.status === 'pending' ? tr('Сохранение…')
                : c.queueReport.status === 'changed'
                  ? tr('Очередь в облаке изменилась. Выберите её для продолжения или сохраните свою версию вручную.')
                  : c.queueReport.status === 'failed' ? (
                    <>
                      {tr('Позиция не сохранена в облаке.')}{' '}
                      <button className="link" disabled={!!busy} onClick={c.retryQueue}>{tr('Повторить')}</button>
                    </>
                  ) : (
                    <>{tr('Позиция сохранена в облаке.')} {clock(c.queueReport.time)} · {c.queueReport.at}</>
                  )}
            </p>
          )}
          {c.syncQueue && resume}
          {c.listReport && <p role="status">{c.listReport}</p>}
        </>
      )}
      {account && !!c.remote.length && (
        <details>
          <summary>{tr("Записи и офлайн-копии · ")}{c.remote.length}</summary>
          <input
            type="search"
            aria-label={tr("Найти в облаке")}
            placeholder={tr("Название или исполнитель")}
            value={query}
            onChange={(e) => {
              filter(e.target.value)
              more(25)
            }}
          />
          <Switch label={tr("Только на этом компьютере")} value={offline} onChange={onlyLocal} />
          {rows.slice(0, limit).map((t, i) => (
            <div className="field" key={t.id}>
              <IconButton
                title={tr("Слушать · ") + t.title}
                icon={Play}
                onClick={() => c.p.play(rows.map(toTrack), i)}
              />
              <span className="grow truncate">
                {t.title}
                <small>
                  {t.artist} · {(t.size / 1048576).toFixed(1)}{tr(" МБ")}</small>
              </span>
              {cached.has(t.id) ? (
                danger('disk' + t.id, 'Убрать с ПК', () =>
                  c.run('Удаление копии', async () => {
                    await c.remove(t.id)
                  }),
                )
              ) : (
                <IconButton
                  disabled={!!busy || !connected}
                  title={tr("Сохранить на ПК")}
                  icon={Download}
                  onClick={() => c.run('На устройство', (job) => c.download([t], job))}
                />
              )}
              {connected &&
                !t.localOnly &&
                danger(t.id, 'Удалить из облака', () =>
                  mutate('Удаление из облака', 'archive', { id: t.id }),
                )}
            </div>
          ))}
          {rows.length > limit && (
            <button className="link" onClick={() => more(limit + 25)}>{tr("Ещё записи")}</button>
          )}
        </details>
      )}
      {connected && snapshot && (
        <>
          <details>
            <summary>{tr("Плейлисты и очередь · версия ")}{snapshot.revision}</summary>
            <p>{tr("Отправка заменит списки и позицию на сервере. Сохраните копию текущей версии перед заменой. Файлы должны быть загружены заранее.")}</p>
            <div className="field">
              {danger('save-' + snapshot.revision, 'Отправить списки и очередь', () => c.run('Сохранение списков', c.publish), c.queuePaused || c.p.loading)}
            </div>
            {!c.syncQueue && resume}
            {snapshot.data.playlists.map((l) => (
              <div key={l.id} className="field">
                <span className="truncate">
                  {l.title} · {l.tracks.length}
                </span>
                <Button onClick={() => c.saveList(l.title + tr(' · копия'), l.tracks.map(asTrack))}>{tr("Копировать")}</Button>
              </div>
            ))}
            <label className="field">{tr("Обновлять офлайн")}<Choice value={c.follow} onChange={(e) => {
              const primary=e.target.value
              change({ personalList: primary, personalLists:primary?c.followed.slice(1).filter(id=>id!==primary):[] })
            }}>
                <option value="">{tr("Не загружать")}</option>
                {!!c.follow && !snapshot.data.playlists.some(l=>l.id===c.follow) && <option value={c.follow}>{offlineLabel('noList')}</option>}
                {snapshot.data.playlists.map((l) => (
                  <option key={l.id} value={l.id}>
                    {l.title}
                  </option>
                ))}
              </Choice>
            </label>
            <small>{tr("Сохраняются только личные аудиофайлы. Позиции из каталога требуют подключения.")}</small>
            {c.follow && <FollowLists cloud={c}/>}
          </details>
          <details>
            <summary>{tr("Резервные копии облака · ")}{c.copies.length}</summary>
            <Button disabled={!!busy} onClick={() => mutate('Создание копии', 'backup')}>{tr("Создать копию")}</Button>
            {c.copies.map((b) => (
              <div className="field" key={b.id}>
                <span>
                  {new Date(b.createdAt).toLocaleString(uiLocale())} · v{b.revision}
                </span>
                {danger('restore' + b.id, 'Восстановить', () =>
                  mutate('Восстановление', 'restore', { id: b.id, revision: snapshot.revision }),
                )}
                {danger('del' + b.id, 'Удалить', () => mutate('Удаление копии', 'deleteCopy', { id: b.id }))}
              </div>
            ))}
          </details>
        </>
      )}
      {connected && info && circle && (
        <details className="circleContainer" onToggle={e=>openFriends(e.currentTarget.open)}>
          <summary>{tr('Друзья и общие записи')}</summary>
          {friends && <Suspense fallback={<p role="status">{tr('Загрузка…')}</p>}>
            <FriendCircle key={account.uid} {...circle} p={c.p} />
          </Suspense>}
        </details>
      )}
      {connected && info && (
        <details>
          <summary>{tr("Устройства · ")}{info.devices.length}</summary>
          <Switch
            label={tr("Принимать команды на этом ПК")}
            value={c.receive}
            onChange={(personalRemote) => change({ personalRemote })}
          />
          {info.devices.map((d) => (
            <div key={d.id} className="field">
              <span className="grow truncate">
                {d.name}
                {d.id === info.deviceId ? tr(" · этот ПК") : ''}
              </span>
              {d.id !== info.deviceId &&
                [
                  ['previous', 'Назад', SkipBack],
                  ['play', 'Играть', Play],
                  ['pause', 'Пауза', Pause],
                  ['next', 'Далее', SkipForward],
                ].map(([action, title, Icon]) => (
                  <IconButton
                    key={action}
                    icon={Icon}
                    disabled={!!busy}
                    title={tr(title) + ' · ' + d.name}
                    onClick={() => c.run('Отправка команды', () => rpc('command', { id: d.id, action }))}
                  />
                ))}
              {danger('revoke' + d.id, 'Отключить', () =>
                c.run('Отзыв доступа', async () => {
                  const { self } = await rpc('revoke', { id: d.id })
                  if (self) {
                    c.reloadProfile()
                    return false
                  }
                  await c.refresh()
                }),
              )}
            </div>
          ))}
        </details>
      )}
    </section>
  )
}
