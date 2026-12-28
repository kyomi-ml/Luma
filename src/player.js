import './host'
import { createListening } from './listening.mjs'
import { filenameTitle } from './mediaState.mjs'
import { receipt } from './manualListens.mjs'
import { directTransport } from './directTransport.mjs'
import { tr } from './uiText.mjs'
import { writer, storedValue } from './storage.mjs'
import { useEffect, useMemo, useRef, useState } from 'react'
import { catalogVersion, fingerprint } from './library.mjs'
import { audioEngine, defaultEQ } from './audio'
import { albumPair, deviceEq, keepsAlbumEdges, outputLevel, playRate, transitionSeconds } from './soundPlan.mjs'
import { useAudioExtras } from './useAudioExtras'
import { levelMode } from './dsp.mjs'
import { replan } from './mix.mjs'
import { markSkipped } from './insights.mjs'
import { continuationSource, continueQueue, insertBatch, moveQueue, planContinuation } from './queuePlan.mjs'
import { QueueOrder } from './queueOrder.mjs'
import { queueText as say } from './queueText.mjs'
import { bounded, failureAction, playbackFailure, retryDelays, retryWait, shareMoment } from './transportPlan.mjs'
export const { call } = window.music
export const engine = audioEngine()
export const clock = (s) =>
  Number.isFinite(s) ? Math.floor(s / 60) + ':' + String(Math.floor(s % 60)).padStart(2, '0') : '0:00'
export { parseLyrics } from './lyricTiming.mjs'
export const unique = (rows) => [...new Map(rows.map((x) => [x.id, x])).values()]
const knownLength = (seconds) => Number.isFinite(seconds) && seconds > 0
function isPrepared(warm, queue, slot, track, quality) {
  return warm?.queue === queue && warm.slot === slot && warm.id === track.id &&
    warm.file === track.file && warm.audio === track.audio && warm.quality === quality
}
export function saved(name, initial) {
  const [value, set] = useState(() => storedValue(name, initial))
  const previous = useRef(value)
  useEffect(() => {
    if (previous.current === value) return
    previous.current = value
    writer.put({ [name]: value })
  }, [value, name])
  return [value, set]
}
export function usePlayer({ resolve, notice, settings, chart, files, change }) {
  const [privateTrack, markPrivate] = useState(false)
  const privateStart = useRef(false)
  // An old lookup cannot become public again after a private → public round trip.
  const privacyScope = useMemo(() => ({}), [!!settings.privateMode])
  const [listening] = useState(() => createListening(writer.put))
  const latestStart = useRef(null)
  useEffect(() => {
    if (settings.privateMode) {
      privateStart.current = true
      latestStart.current = null
      markPrivate(true)
      listening.end()
    }
  }, [settings.privateMode])
  const [queue, setQueue] = useState(() => storedValue('queue', []))
  const [index, setIndex] = useState(() => storedValue('position', 0))
  const [history, setHistory] = saved('history', [])
  const [journal, setJournal] = saved('journal', () =>
    history.filter((t) => !t.failed).map(({ title, artist, at }) => ({ title, artist, at })),
  )
  const [counts, setCounts] = saved('counts', { played: 0, replaced: 0, failed: 0 })
  const [volume, storeVolume] = saved('volume', 0.7)
  const [beforeMute, saveVolume] = saved('beforeMute', 0.65)
  const [baseEq, storeEq] = saved('eq', defaultEQ)
  const [customEq, saveEq] = saved('trackEq', {})
  const [loop, setLoop] = useState({})
  const analysis = useRef(null),
    analyses = useRef({}),
    prepared = useRef(),
    resume = useRef(storedValue('resume', null))
  const persistedQueue = useRef(queue)
  const point = useRef(resume.current)
  const [device, identify] = useState(null)
  const profile = settings.outputs?.[device?.id] ?? settings.outputs?.[device?.name]
  const output = device?.id && profile !== undefined && settings.outputSound?.[device.id]
  const [repeat, setRepeat] = saved('repeat', 0)
  const [shuffle, setShuffle] = saved('shuffle', false)
  const order = useRef(null)
  if (!order.current) order.current = new QueueOrder(queue, index, shuffle, storedValue('queueOrder'))
  const revision = order.current.revision
  const writtenOrder = useRef(null)
  const undo = useRef(null)
  const radioBatch = useRef(null)
  const [playId, setPlayId] = useState(0)
  const [seekId, setSeekId] = useState(0)
  const [playing, setPlaying] = useState(false)
  const [tag, setTag] = useState('')
  const [loading, setLoading] = useState(false)
  const [elapsed, setElapsed] = useState(0)
  const [duration, setDuration] = useState(0)
  const [wave, setWave] = useState(!!order.current.wave)
  const [sleep, setSleep] = useState(null)
  const finiteQueue = useRef(null)
  const [goal, setGoal] = useState(null)
  useEffect(() => {
    if (typeof sleep !== 'number') return
    const handle = setTimeout(
      () => {
        setSleep(null)
        const current = event.current
        if (discovery.current) pauseTransport()
        else if (current.playing || current.loading) current.toggle()
        notice('Таймер сна завершён')
      },
      Math.max(0, sleep - Date.now()),
    )
    return () => clearTimeout(handle)
  }, [sleep])
  const event = useRef({})
  const serial = useRef(0),
    startedSource = useRef(null),
    lastStart = useRef(null)
  const interrupted = useRef(null)
  const discovery = useRef(null)
  const discoveryReturn = useRef(null)
  const pending = useRef(null)
  const stallTimer = useRef(null)
  const allowed = useRef(false)
  const failures = useRef(0)
  const recoveries = useRef({ time: 0, attempts: 0 })
  const [transportStatus, setTransportStatus] = useState(null)
  const [lastFailure, setLastFailure] = useState(null)
  const [preview, setPreview] = useState(null)
  // A transient fallback belongs to one play, not to the user's saved choice.
  const [catalogPlay, setCatalogPlay] = useState(null)
  const requested = resolve(queue[index])
  const active = catalogPlay === playId && requested?.audio ? catalogVersion(queue[index]) : requested
  const selected = active || resolve(chart[0])
  const specific = active && customEq[active.id]
  const localEq = deviceEq(output, baseEq)
  const eq = specific || localEq
  const adjusted = profile !== undefined ? { ...eq, profile } : eq
  const [direct, setDirect] = useState(null)
  const [native] = useState(() => directTransport(window.music,
    (state) => event.current.directUpdate(state),
    (state, reason, error) => event.current.directExit(state, reason, error)))
  const nativeStarted = useRef(false)
  function cancelAlbum() {
    engine.cancelAlbum()
    if (prepared.current?.album) prepared.current = null
  }
  function invalidate() {
    serial.current++
    const stopPreview = discovery.current
    discovery.current = null
    stopPreview?.()
    allowed.current = false
    clearTimeout(stallTimer.current)
    stallTimer.current = null
    interrupted.current = null
    pending.current?.abort()
    pending.current = null
    return serial.current
  }
  function starting() {
    const key = invalidate()
    const request = new AbortController()
    pending.current = request
    allowed.current = true
    setTransportStatus(null)
    window.dispatchEvent(new Event('player-starting'))
    return { key, signal: request.signal }
  }
  function pauseTransport(status = null) {
    invalidate()
    if (loading && point.current) resume.current = point.current
    prepared.current = null
    listening.pause()
    engine.pause()
    setPlaying(false)
    setLoading(false)
    setTransportStatus(status)
  }
  function pauseForWidget() {
    if (native.current() || engine.diagnostics()?.output) return false
    pauseTransport()
    return true
  }
  // The fragment has its own media element and never enters listening stats,
  // the queue, shuffle history, resume data or the Web Audio crossfade slots.
  function openDiscovery(cancel) {
    if (native.current() || engine.diagnostics()?.output) return null
    const resumeOnClose = playing || loading
    const occurrence = order.current.ids[order.current.slot]
    pauseTransport()
    const key = serial.current
    discovery.current = cancel
    window.dispatchEvent(new Event('player-starting'))
    return (resume = true) => {
      if (key !== serial.current || discovery.current !== cancel) return
      discovery.current = null
      if (!resume || !resumeOnClose) return
      // The close can coincide with a track selection, widget request or
      // profile change. These actions must win over the automatic return.
      requestAnimationFrame(() => {
        const now = event.current
        if (serial.current === key && !now.playing && !now.loading && !native.current() &&
          occurrence === order.current.ids[order.current.slot]) now.toggle()
      })
    }
  }
  function directUpdate(state) {
    setDirect(state)
    if (!state.playing) return listening.pause()
    if (!nativeStarted.current) {
      nativeStarted.current = true
      order.current.heard = true
      if (!settings.privateMode && !privateTrack) {
        listening.begin(state.track.id, 'WASAPI Direct')
        record(state.track, 'WASAPI Direct', { decoded: state.duration })
      }
    } else listening.resume()
  }
  function loweredInDirect(state) {
    return state?.levelEdited && state.volume < volume
  }
  function directExit(state, reason, error) {
    listening.end()
    const time = reason === 'ended' ? 0 : state.elapsed
    point.current = resume.current = { id: state.track.id, time }
    lastStart.current = null
    startedSource.current = null
    setElapsed(time)
    setPlaying(false)
    setDirect(null)
    if (sleep === 'track') setSleep(null)
    if (loweredInDirect(state)) setVolume(state.volume, state.beforeMute)
    if (reason === 'failed') notice(tr(error.message))
    if (reason === 'lost') {
      setTransportStatus({ kind: device?.id ? 'device' : 'blocked' })
      notice(tr('WASAPI Direct остановлен. Проверьте устройство вывода.'))
    }
    if (reason === 'ended') notice(tr('Запись завершена. WASAPI Direct отключён.'))
  }
  function startDirect() {
    if (!active?.file || loading || goal || !device?.id || native.current() || engine.diagnostics()?.output) return
    starting()
    setPreview(null)
    engine.pause()
    listening.end()
    prepared.current = null
    analysis.current = null
    setLoop({})
    setPlaying(false)
    nativeStarted.current = false
    native.start(active, device.id, playbackTime(), volume)
  }
  useEffect(() => {
    const close = () => native.stop()
    const off = window.music.events(native.event)
    window.addEventListener('pagehide', close)
    return () => {
      off()
      window.removeEventListener('pagehide', close)
      close()
    }
  }, [native])
  useEffect(() => {
    const current = native.current()
    if (current && (active?.file !== current.track.file || active?.id !== current.track.id)) native.stop()
  }, [active?.file, active?.id])
  const sound = useRef()
  sound.current = settings.outputSound || {}
  function setDevice(next) {
    // Stopping Direct queues React updates. Use the actual outgoing level now,
    // before applying a remembered volume for the new device.
    const current = native.current()
    const outgoing = loweredInDirect(current) ? current : { volume, beforeMute }
    if (current && current.device !== next.id) native.stop('lost')
    const target = outputLevel(settings, next, outgoing.volume, outgoing.beforeMute)
    if (device && device.id !== next.id) {
      cancelAlbum()
      const needsPause = settings.pauseDisconnect || !next.id || target.volume > 0.25
      if (discovery.current || (current && current.device !== next.id) ||
          (needsPause && (playing || loading || interrupted.current?.autoplay)) ||
          ['blocked', 'device'].includes(transportStatus?.kind))
        pauseTransport({ kind: next.id ? 'device' : 'blocked' })
    }
    identify(next)
    storeVolume(target.volume)
    saveVolume(target.beforeMute)
    engine.volume(target.volume)
    if (next.id && settings.lastSoundOutput !== next.id) change({ lastSoundOutput: next.id })
  }
  function rememberOutput(on) {
    if (!device?.id) return
    const outputs = { ...settings.outputs }
    const outputSound = { ...sound.current }
    if (on) {
      outputs[device.id] = profile ?? localEq.profile ?? ''
      outputSound[device.id] = { eq: localEq, volume: volume || beforeMute }
    } else {
      delete outputs[device.name]
      delete outputs[device.id]
      delete outputSound[device.id]
    }
    sound.current = outputSound
    change({ outputs, outputSound })
  }
  function updateOutput(patch) {
    if (!device?.id || profile === undefined) return false
    const current = sound.current[device.id] || { eq: localEq, volume: volume || beforeMute }
    sound.current = { ...sound.current, [device.id]: { ...current, ...patch } }
    change({ outputSound: sound.current })
    return true
  }
  function setVolume(value, previous = volume) {
    if (!Number.isFinite(value)) return
    if (native.current()) {
      if (native.current().loading) return native.stop()
      return native.command('gain', value)
    }
    const level = Math.min(1, Math.max(0, value))
    if (level) updateOutput({ volume: level })
    else if (previous) saveVolume(previous)
    storeVolume(level)
  }
  function setEq(next) {
    if (specific) saveEq((old) => ({ ...old, [active.id]: next }))
    else if (!updateOutput({ eq: next })) storeEq(next)
  }
  function toggleEq(enable) {
    if (active)
      saveEq((old) => {
        const next = { ...old }
        if (enable) next[active.id] = eq
        else delete next[active.id]
        return next
      })
  }
  useEffect(() => {
    engine.pitch(eq.pitch || 0)?.catch(() => notice('Не удалось изменить тональность'))
  }, [eq.pitch])
  useEffect(() => {
    if (!loop.b || !playing) return
    const id = setInterval(() => {
      if (engine.current.currentTime >= loop.b) seek(loop.a)
    }, 40)
    return () => clearInterval(id)
  }, [loop, playing, playId])
  // Until the first play the media element has no position. A live zero after a seek
  // is intentional and must take precedence over a previously saved resume point.
  function playbackTime() {
    if (!active) return 0
    const output = native.current()
    let time = 0
    if (output && output.track.id === active.id) time = output.elapsed
    else if (lastStart.current === active.id) time = engine.current.currentTime
    else if (point.current?.id === active.id) time = point.current.time
    return Number.isFinite(time) && time >= 0 ? time : 0
  }
  // The slot and resume point always travel together. Ordinary ticks never rewrite the list.
  useEffect(() => {
    if (privateTrack || settings.privateMode) return
    const checkpoint = () => {
      listening.save()
      if (settings.resume === false || !active) point.current = null
      else if (native.current() || (duration && lastStart.current === active.id)) {
        const t = playbackTime()
        point.current = { id: active.id, time: !native.current() && t >= duration - 1 ? 0 : t }
      } else if (point.current?.id !== active.id) point.current = null
      const patch = { position: index, resume: point.current }
      const route = order.current
      if (route.rows === queue && route.slot === index &&
          (writtenOrder.current?.route !== route || writtenOrder.current.revision !== route.revision ||
        writtenOrder.current.wave !== wave || writtenOrder.current.heard !== route.heard)) {
        patch.queueOrder = route.snapshot(wave)
        writtenOrder.current = { route, revision: route.revision, wave, heard: route.heard }
      }
      if (persistedQueue.current !== queue) {
        patch.queue = queue
        persistedQueue.current = queue
      }
      writer.put(patch)
    }
    checkpoint()
    const timer = playing || direct?.playing ? setInterval(checkpoint, 2000) : null
    window.addEventListener('checkpoint', checkpoint)
    return () => {
      clearInterval(timer)
      window.removeEventListener('checkpoint', checkpoint)
    }
  }, [
    queue,
    index,
    playId,
    playing,
    active?.id,
    duration,
    direct?.playing,
    privateTrack,
    settings.privateMode,
    settings.resume,
    revision,
    wave,
  ])
  const waveFilter = useMemo(() => {
    if (!wave || !settings.noRepeat || finiteQueue.current === queue) return null
    const since = Date.now() - settings.noRepeat * 86400000
    const recent = new Set(journal.filter((t) => t.at > since).map(fingerprint))
    return (t) => !recent.has(fingerprint(t))
  }, [wave, settings.noRepeat, journal, queue])
  const nextSlot = useMemo(
    () => order.current.next(finiteQueue.current === queue ? 0 : repeat, true, waveFilter),
    [queue, index, revision, repeat, shuffle, waveFilter],
  )
  const manualNextSlot = useMemo(
    () => repeat === 2 ? order.current.next(0, false, waveFilter) : nextSlot,
    [nextSlot, queue, index, revision, repeat, shuffle, waveFilter],
  )
  const nextTrack = nextSlot >= 0 ? resolve(queue[nextSlot]) : null
  const rate = preview ?? playRate(settings)
  const album = engine.album && rate === 1 && !loop.b && !shuffle && !wave &&
    nextSlot === index + 1 && albumPair(active, nextTrack, settings)
  useEffect(() => {
    let valid = true
    const audio = engine.current
    if (
      !playing ||
      loading || sleep === 'track' ||
      !(settings.gapless || settings.adaptiveTransition || shuffle || settings.autoDJ || settings.fade) ||
      nextSlot === index || !nextTrack
    ) {
      prepared.current = null
      return
    }
    const next = nextTrack
    if (isPrepared(prepared.current, queue, nextSlot, next, next.quality || settings.quality) &&
      !!prepared.current.album === !!album) return
    prepared.current = null
    const timer = setTimeout(
      async () => {
        try {
          const source = next.file
            ? { url: await call('fileUrl', next.file), tag: next.format || 'Файл' }
            : await call('stream', next.id, !!next.audio, next.quality || settings.quality)
          if (valid && audio === engine.current && !audio.paused && !audio.ended) {
            prepared.current = {
              queue, slot: nextSlot, id: next.id, file: next.file, audio: next.audio,
              quality: next.quality || settings.quality, source, album,
            }
            engine.prepare(source.url, album, next.replayGain)
          }
        } catch {}
      },
      Math.max(album ? 80 : 500, ((duration - audio.currentTime - 12) * 1000) / rate),
    )
    return () => {
      valid = false
      clearTimeout(timer)
      if (album && audio === engine.current && !audio.ended) cancelAlbum()
    }
  }, [
    playId,
    album,
    device?.id,
    seekId,
    playing,
    loading,
    sleep,
    duration,
    index,
    shuffle,
    repeat,
    queue,
    settings.gapless,
    settings.adaptiveTransition,
    rate,
    settings.quality,
    settings.autoDJ,
    settings.fade,
    nextSlot,
    nextTrack?.file,
    nextTrack?.audio,
    nextTrack?.quality,
  ])
  useEffect(() => engine.volume(volume), [volume])
  useEffect(
    () => engine.configure(settings.slowed ? { ...adjusted, effect: 'Реверберация' } : adjusted),
    [eq, settings.slowed, profile],
  )
  const normalization = levelMode(settings)
  const audioExtras = useAudioExtras({
    settings, eq, device, sleep, playing, direct, elapsed, duration, loading, change, setEq, localEq, profile,
    specific, volume, beforeMute, playId, active, native, engine, notice, analysis, queue, index, loop, rate,
  })
  useEffect(() => {
    engine.normalize(normalization)
    if (!playing || normalization === 'off') return
    const timer = setInterval(() => engine.normalize(normalization), 160)
    return () => clearInterval(timer)
  }, [playing, normalization])
  useEffect(() => {
    if (loading || !playing || !active?.file || active.replayGain || !['track', 'album'].includes(normalization))
      return
    // Older libraries have no stored ReplayGain. The service accepts only already-mounted opaque keys.
    let live = true
    const audio = engine.current
    call('readCatalogTags', [active.file]).then(([tags]) => {
      if (live && tags?.replayGain) engine.tagLevel(audio, tags.replayGain)
    }).catch(() => {})
    return () => { live = false }
  }, [loading, playing, active?.file, active?.replayGain, normalization, playId])
  useEffect(() => {
    if (!goal || goal.edited || !playing || loading || finiteQueue.current !== queue) return
    const planned = replan(
      goal,
      queue,
      index,
      settings,
      analyses.current,
      engine.current.currentTime,
      duration,
    )
    if (planned !== queue) {
      finiteQueue.current = planned
      order.current = order.current.rebase(planned, index)
      setQueue(planned)
    }
  }, [
    goal,
    playing,
    loading,
    rate,
    settings.fade,
    settings.gapless,
    settings.autoDJ,
    settings.adaptiveTransition,
    settings.trimLong,
    settings.skipSilence,
    settings.keepAlbumEdges,
  ])
  const djFade = useRef(5)
  useEffect(() => {
    if (!playing || !settings.autoDJ) return
    const bins = new Uint8Array(8),
      beats = []
    let last = 0,
      avg = 80
    const timer = setInterval(() => {
      engine.spectrum.getByteFrequencyData(bins)
      const power = (bins[1] + bins[2] + bins[3]) / 3,
        now = performance.now()
      avg = avg * 0.88 + power * 0.12
      if (power > avg * 1.14 && power > 70 && now - last > 320) {
        const dt = now - last
        last = now
        if (dt < 880) {
          beats.push(dt)
          if (beats.length > 16) beats.shift()
          const beat = [...beats].sort((a, b) => a - b)[Math.floor(beats.length / 2)]
          if (beats.length > 3) djFade.current = (8 * beat) / 1000
        }
      }
    }, 45)
    return () => clearInterval(timer)
  }, [playing, settings.autoDJ, active?.id])
  useEffect(() => {
    if (engine.album) {
      if (rate !== 1 && playing && !loading)
        play(queue, index, wave, false, { at: playbackTime(), reconnect: true, bypassAlbum: true })
      return
    }
    engine.current.playbackRate = rate
    engine.current.preservesPitch = !settings.slowed
  }, [rate, settings.slowed, playing, loading])
  function record(t, source, { failed = false, decoded } = {}) {
    if (privateStart.current || event.current.settings.privateMode || settings.privateMode) return
    if (!failed) {
      const row = {
        title: t.title, artist: t.artist, at: Date.now(), skipped: false,
        eventId: listening.currentId(),
        seconds: knownLength(t.seconds) ? t.seconds : knownLength(decoded) ? decoded : 0,
        ...(filenameTitle(t) && { titleFromFile: true }),
      }
      latestStart.current = row
      setJournal((j) => [row, ...j].slice(0, 12000))
    }
    setHistory((h) => [{ ...t, at: Date.now(), source, failed }, ...h].slice(0, 350))
    setCounts((c) => ({
      played: c.played + Number(!failed),
      replaced: c.replaced + Number(!failed && !!t.changed),
      failed: c.failed + Number(failed),
    }))
  }
  // Some streams only publish a finite duration after playback starts.
  // Match the exact listen, including when a track repeats or reconnects.
  function completeJournalLength(seconds) {
    const row = latestStart.current
    if (!knownLength(seconds) || !row?.eventId || knownLength(row.seconds) ||
      row.eventId !== listening.currentId() || privateStart.current) return
    setJournal((rows) => {
      if (rows[0]?.eventId !== row.eventId || knownLength(rows[0].seconds)) return rows
      return [{ ...rows[0], seconds }, ...rows.slice(1)]
    })
  }
  async function play(list, i = 0, radio = false, transition = false, options = {}) {
    const { at, reconnect = false, recovery = false, direction = 'jump', skip = false } = options
    if (!list[i]) return
    if (native.current()) {
      native.stop()
      if (transition) return
    }
    if (list !== finiteQueue.current) {
      finiteQueue.current = null
      setGoal(null)
    }
    if (sleep === 'track' && (list !== queue || i !== index)) setSleep(null)
    const { key, signal } = starting()
    if (!reconnect) {
      setPreview(null)
      recoveries.current = { time: 0, attempts: 0 }
    }
    if (!skip) failures.current = 0
    if (list !== order.current.rows) {
      order.current = new QueueOrder(list, i, shuffle && list !== finiteQueue.current)
      order.current.heard = false
      undo.current = radioBatch.current = null
      setLastFailure(null)
    } else order.current.select(i, direction, true)
    const occurrence = order.current.ids[i]
    // Starting at a position received from another PC is a new local listen.
    // Only the same interrupted transport may resume an existing interval.
    if (!reconnect) listening.end()
    else listening.pause()
    setPlayId(key)
    proposal.current = null
    suggest(null)
    lastStart.current = null
    const requestedTrack = resolve(list[i])
    let t = requestedTrack
    setLoop({})
    analysis.current = null
    // A skip or reconnect can still run from a previous play closure.
    const privateRequest = !!event.current.settings.privateMode || event.current.privacyScope !== privacyScope
    const startAt = at ?? (list === queue && i === index && resume.current?.id === t.id &&
      !privateRequest && settings.resume !== false ? resume.current.time : 0)
    resume.current = null
    point.current = startAt ? { id: t.id, time: startAt } : null
    privateStart.current = privateRequest || !!(reconnect && privateTrack)
    markPrivate(privateStart.current)
    setQueue(list)
    setIndex(i)
    setWave(radio)
    setLoading(true)
    setTag('')
    setElapsed(startAt)
    setDuration(0)
    if (!transition) {
      engine.pause()
      setPlaying(false)
    }
    let source, failure
    let attempts = recovery ? recoveries.current.attempts : 0
    const wait = async () => {
      engine.pause()
      setPlaying(false)
      setTransportStatus({ kind: 'reconnecting', attempt: attempts + 1 })
      await retryWait(signal, retryDelays[attempts++])
    }
    try {
      if (recovery) {
        failure = recovery
        if (failureAction(recovery, attempts) !== 'retry') throw Error(recovery)
        await wait()
      }
      const warm = prepared.current
      let quality = t.quality || settings.quality
      if (isPrepared(warm, list, i, t, quality)) source = warm.source
      const handover = transition && !!source && warm.album
      if (!handover) cancelAlbum()
      const usePcm = !options.bypassAlbum && !shuffle && !radio && repeat !== 2 &&
        (handover || (t.file && list[i + 1] && albumPair(t, resolve(list[i + 1]), settings)))
      const precise = reconnect && (usePcm || options.bypassAlbum)
      let message = ''
      for (;;) {
        let media = false
        try {
          if (!source) {
            setTransportStatus({ kind: t.file ? 'reading' : 'stream' })
            source = await bounded(signal, async () => t.file
              ? { url: await call('fileUrl', t.file), tag: t.format || (t.changed ? 'Своя версия' : 'Файл') }
              : call('stream', t.id, !!t.audio, quality))
          }
          signal.throwIfAborted()
          if (t.audio && source.tag !== 'Оригинал') t = catalogVersion(list[i])
          setTag(source.tag)
          setTransportStatus({ kind: engine.ctx.state === 'suspended' ? 'output' : 'decoding' })
          media = true
          await bounded(signal, (attempt) => engine.load(
            source.url,
            transition && !message && !attempts ? transitionSeconds(settings, active, t, analyses.current, djFade.current) : 0,
            reconnect ? rate : playRate(settings),
            settings.slowed,
            settings.autoDJ || settings.adaptiveTransition || settings.fadeCurve === 'equalPower',
            t.file ? t.replayGain : null,
            attempt,
            startAt,
            { album: usePcm, precise },
          ))
          signal.throwIfAborted()
          break
        } catch (error) {
          if (signal.aborted) return
          if (usePcm && error?.name === 'AbortError') return pauseTransport()
          failure = playbackFailure(error, t, media ? engine.current.error : null)
          if (failure === 'deviceError' || failure === 'login') throw error
          if (!t.file && t.audio) {
            t = catalogVersion(list[i])
            quality = t.quality || settings.quality
            message = 'Оригинал недоступен. Играет версия Яндекса.'
          } else if (!t.file && source?.preferred && quality !== 320) {
            quality = 320
            message ||= 'Выбрано следующее доступное качество.'
          } else if (failureAction(failure, attempts) === 'retry') await wait()
          else throw error
          source = null
        }
      }
      if (requestedTrack.audio && !t.audio) setCatalogPlay(key)
      if (message) notice(message)
      const length = Number.isFinite(engine.current.duration) ? engine.current.duration : t.seconds || 0
      setDuration(length)
      if (startAt > 0 && (!length || startAt < length - (precise ? 0 : 1)) &&
        Math.abs(engine.current.currentTime - startAt) > 0.4) engine.current.currentTime = startAt
      setElapsed(engine.current.currentTime)
      if (recovery) recoveries.current = { time: startAt, attempts }
      startedSource.current = { file: requestedTrack.file, audio: requestedTrack.audio }
      lastStart.current = t.id
      order.current.heard = true
      failures.current = 0
      setLastFailure((failed) => failed?.occurrence === occurrence ? null : failed)
      setTransportStatus(null)
      setPlaying(true)
      if (reconnect) {
        completeJournalLength(engine.current.duration)
        listening.resume()
      } else {
        if (!privateStart.current && !settings.privateMode && !event.current.settings.privateMode)
          listening.begin(t.id, source.tag)
        record(t, source.tag, { decoded: engine.current.duration })
      }
    } catch (error) {
      if (signal.aborted) return
      allowed.current = false
      engine.pause()
      listening.pause()
      setPlaying(false)
      setTag('Ошибка')
      if (!reconnect || !privateTrack) record(t, 'Ошибка', { failed: true })
      const kind = failure || playbackFailure(error, t)
      const policy = failureAction(kind, attempts, failures.current, settings.skipUnavailable && sleep !== 'track')
      setLastFailure({ occurrence, track: list[i].id, time: startAt, kind })
      if (policy === 'skip') {
        const next = order.current.next(0, true, waveFilter)
        if (next >= 0 && next !== order.current.slot) {
          failures.current++
          notice(say('skipped'))
          return play(order.current.rows, next, radio, false, { direction: 'next', skip: true })
        }
      }
      setTransportStatus({ kind: policy === 'limit' ? 'limit' : kind, retry: true })
      resume.current = { id: t.id, time: startAt }
      notice(say(policy === 'limit' ? 'limit' : kind))
    } finally {
      if (key === serial.current) setLoading(false)
    }
  }

  function retryTrack() {
    const route = order.current
    if (!lastFailure || native.current()) return
    const slot = route.ids.indexOf(lastFailure.occurrence)
    if (route.rows[slot]?.id === lastFailure.track)
      return play(route.rows, slot, wave, false, { at: lastFailure.time })
  }

  async function toggle() {
    const current = native.current()
    if (current) {
      if (current.loading) return native.stop()
      if (!current.playing) starting()
      return native.command(current.playing ? 'pause' : 'play')
    }
    if (loading || playing) return pauseTransport()
    if (!active) return play(chart)
    if (transportStatus?.kind === 'blocked' && !device?.id) return notice(say('blocked'))
    if (transportStatus?.retry && lastFailure) return retryTrack()
    if (lastStart.current !== active.id || engine.current.error || engine.current.ended)
      return play(queue, index, wave)
    if (engine.album && rate !== 1)
      return play(queue, index, wave, false, { at: playbackTime(), reconnect: true, bypassAlbum: true })
    const { signal, key } = starting()
    const time = playbackTime()
    const audio = engine.current
    const pcm = engine.album
    setLoading(true)
    setTransportStatus({ kind: 'output' })
    try {
      await bounded(signal, async (attempt) => {
        await engine.ctx.resume()
        attempt.throwIfAborted()
        return audio.play()
      })
      if (!signal.aborted) {
        listening.resume()
        setPlaying(true)
        setTransportStatus(null)
      }
    } catch (error) {
      if (signal.aborted) return
      if (pcm && error?.name === 'AbortError') return pauseTransport()
      return play(queue, index, wave, false, { at: time, reconnect: true, bypassAlbum: pcm })
    } finally {
      if (key === serial.current) setLoading(false)
    }
  }
  // Proposals are transient until played. Removing one never rewrites the user's queue.
  const proposal = useRef(null)
  const [suggested, suggest] = useState(null)
  const atEnd = queue.length > 0 && nextSlot < 0
  const source = continuationSource(active, settings, wave)
  const local = source === 'library'
  const offerKey = useMemo(
    () => ({ source }),
    [playId, source, settings.noRepeat, settings.privateMode, local && files, local && queue, source === 'catalog' && chart],
  )
  const canSuggest =
    atEnd && source !== 'stop' && !repeat && queue !== finiteQueue.current && sleep !== 'track'
  function nextOffer() {
    if (proposal.current?.key === offerKey) return proposal.current
    const offer = { key: offerKey, rows: [] }
    proposal.current = offer
    offer.task = planContinuation({
      source,
      active,
      files,
      queue,
      journal,
      days: settings.noRepeat,
      chart,
      recommend: call,
    }).then(({ reason, rows }) => {
      offer.reason = reason
      offer.rows = rows
      if (proposal.current === offer) suggest(rows[0] || null)
    })
    return offer
  }
  useEffect(() => {
    if (!canSuggest || !active) {
      proposal.current = null
      suggest(null)
      return
    }
    if (!playing || loading) return
    const timer = setTimeout(nextOffer, 1200)
    return () => clearTimeout(timer)
  }, [playing, loading, offerKey, canSuggest])
  async function step(delta = 1, automatic = false) {
    const output = native.current()
    if (output && automatic) return
    const route = order.current
    if (delta < 0 && !route.shuffle && (output?.elapsed ?? elapsed) > 4) return seek(0)
    const started = output ? nativeStarted.current : lastStart.current
    const remaining = output ? output.duration - output.elapsed : duration - engine.current.currentTime
    const skipped =
      !automatic && delta > 0 && !privateTrack && !settings.privateMode && started && remaining > 3
        ? latestStart.current
        : null
    if (output) native.stop()
    if (automatic && sleep === 'track') {
      setSleep(null)
      pauseTransport()
      notice('Таймер сна завершён')
      return
    }
    if (!route.rows.length) return play(chart)
    const finite = finiteQueue.current === route.rows
    const target = delta < 0 ? route.previous() : route.next(finite ? 0 : repeat, automatic, waveFilter)
    const markSkip = () => {
      if (skipped && latestStart.current === skipped) setJournal((j) =>
        markSkipped(j, skipped.eventId && skipped.eventId === j[0]?.eventId ? j[0] : skipped))
    }
    if (target >= 0) {
      markSkip()
      return play(route.rows, target, wave, automatic, { direction: delta < 0 ? 'back' : 'next' })
    }
    if (delta < 0) return seek(0)
    if (finite) {
      if (!automatic) return notice('Конец микса')
      setGoal(null)
      pauseTransport()
      notice('Микс завершён')
      return
    }
    if (source !== 'stop') {
      const { signal, key } = starting()
      setLoading(true)
      setTransportStatus({ kind: 'waiting' })
      const offer = nextOffer()
      try {
        await bounded(signal, () => offer.task)
      } catch {
        if (signal.aborted) return
        proposal.current = null
        notice(say('timeout'))
        return
      } finally {
        if (key === serial.current) {
          setLoading(false)
          setTransportStatus(null)
        }
      }
      const live = order.current
      if (signal.aborted || live.ids[live.slot] !== route.ids[route.slot]) return
      // An explicit choice made during a network lookup always wins.
      const manual = live.next(0, automatic, waveFilter)
      if (manual >= 0) {
        markSkip()
        return play(live.rows, manual, wave, automatic, { direction: 'next' })
      }
      if (event.current.offerKey !== offerKey) return
      const next = continueQueue(live.rows, live.slot, offer.rows, offer.reason, false)
      if (next) {
        markSkip()
        order.current = live.rebase(next.queue, next.previousSlot, next.source)
        return play(next.queue, next.index, wave, automatic, { direction: 'next' })
      }
    }
    if (!automatic) notice(route.shuffle ? say('cycle') : 'Конец очереди')
  }
  // A restored queue has descriptive durations before any source is open.
  // Advertise the same transport limit we can actually seek against.
  function seekLimit(output) {
    if (output) return output.wave && !output.loading ? output.duration : 0
    if (!active || loading || lastStart.current == null || lastStart.current !== active.id) return 0
    const length = engine.current.duration
    return Number.isFinite(length) ? length : duration
  }
  function seek(t) {
    if (!Number.isFinite(t)) return false
    const output = native.current()
    const end = seekLimit(output)
    if (!Number.isFinite(end) || end <= 0) return false
    if (output) {
      native.command('seek', t)
      setSeekId((value) => value + 1)
      return true
    }
    cancelAlbum()
    engine.current.currentTime = Math.max(0, Math.min(t, end))
    setElapsed(engine.current.currentTime)
    setSeekId((value) => value + 1)
    window.dispatchEvent(new Event('checkpoint'))
    return true
  }
  function changeOrder(next, remember = true) {
    const current = order.current
    if (current === next) return
    cancelAlbum()
    undo.current = remember ? { before: current, after: next, revision: next.revision } : null
    if (finiteQueue.current === current.rows) {
      finiteQueue.current = next.rows
      setGoal((g) => g && { ...g, pool: [], edited: true })
    }
    if (lastFailure && next.ids.indexOf(lastFailure.occurrence) < 0) setLastFailure(null)
    const batch = radioBatch.current
    if (batch && !next.ids.some((id, i) => id >= batch.start && id <= batch.end && !next.rows[i].queuedByHand))
      radioBatch.current = null
    order.current = next
    prepared.current = null
    setQueue(next.rows)
    setIndex(next.slot)
  }

  function manualQueue(update) {
    const current = order.current
    const next = typeof update === 'function' ? update(current.rows) : update
    if (next !== current.rows) changeOrder(current.rebase(next, current.slot))
  }

  function editQueue(from, to) {
    const current = order.current
    const next = moveQueue(current.rows, current.slot, from, to)
    if (!next) return
    const changed = current.rebase(next.queue, next.index, next.source)
    if (to !== null) changed.prioritize(to, to === next.index + 1)
    changeOrder(changed)
  }

  function enqueueBatch(rows, options = {}) {
    const current = order.current
    const next = insertBatch(current.rows, current.slot, rows, options)
    if (!next) return 0
    const changed = current.rebase(next.queue, current.slot, next.source)
    if (!options.append)
      for (let i = current.slot + 1; i < next.end; i++) changed.prioritize(i)
    if (options.radio && current.rows.length) {
      radioBatch.current = {
        anchor: radioBatch.current?.anchor ?? current.ids[current.slot],
        time: radioBatch.current?.time ?? playbackTime(),
        start: radioBatch.current?.start ?? changed.ids[next.start],
        end: changed.ids[next.end - 1],
      }
    }
    changeOrder(changed)
    return next.end - next.start
  }

  function returnFromRadio() {
    const batch = radioBatch.current
    if (!batch) return
    radioBatch.current = null
    const current = order.current
    const kept = []
    current.ids.forEach((id, i) => {
      if (id < batch.start || id > batch.end || current.rows[i].queuedByHand) kept.push(i)
    })
    if (!kept.length || kept.length === current.rows.length) return
    const position = kept.indexOf(current.slot)
    const anchor = kept.findIndex((i) => current.ids[i] === batch.anchor)
    const slot = position >= 0 ? position : Math.max(0, anchor)
    const next = current.rebase(kept.map((i) => current.rows[i]), slot, (i) => kept[i])
    changeOrder(next, false)
    if (position >= 0) return
    const time = anchor >= 0 ? batch.time : 0
    if (playing || loading) return play(next.rows, slot, wave, false, { at: time })
    if (native.current()) native.stop()
    pauseTransport()
    listening.end()
    point.current = resume.current = { id: next.rows[slot].id, time }
    lastStart.current = null
    setElapsed(time)
    setDuration(0)
    setTag('')
  }

  function undoQueue() {
    const prior = undo.current
    if (!prior || prior.after !== order.current || prior.revision !== order.current.revision) return
    if (radioBatch.current?.start >= prior.before.nextId) radioBatch.current = null
    prior.before.heard = prior.after.heard && prior.before.ids[prior.before.slot] === prior.after.ids[prior.after.slot]
    changeOrder(prior.before, false)
  }

  async function copyMoment() {
    if (!active) return false
    const moment = shareMoment(active, playbackTime(), say('local'))
    try {
      if (await call('copyMoment', moment.text) !== true) throw Error()
      notice(say(moment.link ? 'copiedLink' : 'copied'))
      return true
    } catch {
      notice(say('copyError'))
      return false
    }
  }

  function recover(audio, kind) {
    if (native.current() || !allowed.current || audio !== engine.current || loading ||
        !active || lastStart.current !== active.id) return
    // Some devices report zero after the connection to the source disappears.
    const time = playbackTime() || (audio.error ? elapsed : 0)
    if (engine.album) return play(queue, index, wave, false, { at: time, reconnect: true, bypassAlbum: true })
    if (time - recoveries.current.time > 12) recoveries.current.attempts = 0
    play(queue, index, wave, false, {
      at: time,
      reconnect: true,
      recovery: kind,
    })
  }
  event.current = {
    directUpdate,
    directExit,
    offerKey,
    privacyScope,
    duration,
    loop,
    step,
    toggle,
    seek,
    loading: direct?.loading ?? loading,
    settings,
    repeat: queue === finiteQueue.current ? 0 : repeat,
    queue,
    index,
    wave,
    sleep,
    active,
    recover,
    nextTrack,
    nextSlot,
    transportStatus,
    playing: direct?.playing ?? playing,
  }
  useEffect(() => {
    const media = engine.tracks.flatMap(({ audio, pcm }) => [audio, pcm])
    for (const audio of media) {
      // During a crossfade the old slot remains engine.current until the next
      // stream resolves. play() clears lastStart synchronously and restores it
      // only once the selected track has actually started.
      const ownsClock = () => !native.current() && audio === engine.current && lastStart.current != null
      const resumed = () => {
        clearTimeout(stallTimer.current)
        stallTimer.current = null
        setTransportStatus((status) => status?.kind === 'stalled' ? null : status)
        listening.resume()
      }
      audio.onplaying = () => {
        if (native.current() || !allowed.current) return audio.pause()
        if (ownsClock() && !audio.paused) {
          resumed()
          setPlaying(true)
        }
      }
      audio.onwaiting = () => {
        if (!ownsClock() || !allowed.current || audio.paused || event.current.loading) return
        listening.pause()
        if (stallTimer.current != null) return
        setTransportStatus({ kind: 'stalled' })
        stallTimer.current = setTimeout(() => event.current.recover(audio, 'timeout'), 12000)
      }
      audio.onerror = () => {
        if (ownsClock() && audio.error && audio.error.code !== 1)
          event.current.recover(audio, playbackFailure(audio.error, event.current.active, audio.error))
      }
      audio.onseeking = () => {
        if (ownsClock()) listening.pause()
      }
      audio.onseeked = () => {
        if (ownsClock() && !audio.paused && audio.readyState >= 3) resumed()
      }
      audio.onpause = () => {
        if (native.current()) return
        if (audio === engine.current && audio.paused) {
          listening.pause()
          setPlaying(false)
        }
      }
      audio.ondurationchange = () => {
        if (!ownsClock() || !Number.isFinite(audio.duration)) return
        setDuration(audio.duration)
        completeJournalLength(audio.duration)
      }
      audio.ontimeupdate = () => {
        if (!ownsClock()) return
        const e = event.current
        setElapsed(audio.currentTime)
        const end = Number.isFinite(audio.duration) ? audio.duration : e.duration
        const info = keepsAlbumEdges(e.queue[e.index], e.settings) ? null : analysis.current
        const trim = info && (e.settings.trimLong ? info.outro : e.settings.skipSilence ? info.last : 0)
        const next = e.nextTrack
        if (
          trim &&
          !next &&
          finiteQueue.current === e.queue &&
          audio.currentTime >= trim &&
          !audio.paused &&
          !e.loading &&
          !e.loop.b
        ) {
          lastStart.current = null
          engine.pause()
          e.step(1, true)
          return
        }
        const fade = transitionSeconds(e.settings, e.queue[e.index], next, analyses.current, djFade.current)
        if (
          !audio.paused &&
          !e.loop.b &&
          end > 8 &&
          (trim || end) - audio.currentTime < fade * audio.playbackRate &&
          (fade > 0 || trim) &&
          e.sleep !== 'track' &&
          !e.loading &&
          e.repeat !== 2 &&
          e.nextSlot >= 0 && e.nextSlot !== e.index
        ) {
          e.step(1, true)
        }
      }
      audio.onended = () => {
        if (allowed.current && ownsClock() && !event.current.loading) event.current.step(1, true)
      }
    }
    return () => {
      // Discard delayed stream responses from a profile that has been closed.
      invalidate()
      for (const audio of media) {
        audio.onplaying = audio.onwaiting = audio.onseeking = audio.onseeked = audio.onpause = null
        audio.ondurationchange = audio.ontimeupdate = audio.onended = audio.onerror = null
      }
      engine.release()
    }
  }, [])
  useEffect(() => {
    // A prepared track can start before React commits the new slot. Only reload a changed
    // version of the active recording, never clear the transport state of a fresh handover.
    const started = startedSource.current
    if (loading || !requested || !started || requested.id !== lastStart.current) return
    if (requested.file === started.file && requested.audio === started.audio) return
    if (playing) play(queue, index, wave)
    else lastStart.current = null
  }, [requested?.file, requested?.audio, loading])
  return {
    ...audioExtras,
    playId,
    seekId,
    openDiscovery,
    discoveryReturn,
    pauseForWidget,
    transportStatus: direct?.loading ? { kind: 'output' } : transportStatus,
    retryTrack,
    lastFailure,
    copyMoment,
    disconnect() {
      if (native.current()) return native.stop('lost')
      if (discovery.current) return pauseTransport({ kind: 'service' })
      prepared.current = null
      if (!active || interrupted.current || (!playing && !loading && !lastStart.current)) return
      const time = playbackTime()
      const autoplay = playing || loading
      const continuing = lastStart.current != null
      const key = invalidate()
      interrupted.current = { key, id: active.id, time, autoplay, continuing }
      window.dispatchEvent(new Event('checkpoint'))
      listening.pause()
      engine.pause()
      setLoading(false)
      setPlaying(false)
      if (autoplay) setTransportStatus({ kind: 'service' })
      lastStart.current = null
      resume.current = { id: active.id, time }
    },
    reconnect() {
      const old = interrupted.current
      interrupted.current = null
      if (old && old.key === serial.current && old.id === active?.id && old.autoplay)
        play(queue, index, wave, false, { at: old.time, reconnect: old.continuing })
    },
    device,
    direct,
    startDirect,
    stopDirect: () => native.stop(),
    setDevice,
    rememberOutput,
    analyses,
    goal,
    finite: queue === finiteQueue.current,
    suggestion:
      canSuggest && suggested && proposal.current?.key === offerKey && proposal.current.rows[0] === suggested
        ? { ...suggested, suggestion: proposal.current.reason }
        : null,
    dismissSuggestion() {
      const offer = proposal.current
      if (!offer || !suggested) return
      offer.rows = offer.rows.filter((t) => t.id !== suggested.id)
      suggest(offer.rows[0] || null)
    },
    loop,
    setLoop,
    analysis,
    toggleEq,
    specific,
    profile,
    baseEq,
    storeEq,
    rate: direct ? 1 : rate,
    previewRate(value) {
      if (!native.current() && (value === 0.75 || value === null)) setPreview(value)
    },
    previewActive: !direct && preview === 0.75,
    queue,
    queueEntries: order.current.ids,
    nextSlot,
    manualNextSlot,
    canUndoQueue: undo.current?.after === order.current && undo.current.revision === revision,
    undoQueue,
    clearUpcoming: () => changeOrder(order.current.clear()),
    clearSuggestions: () => changeOrder(order.current.clear(true)),
    enqueueBatch,
    returnFromRadio,
    hasRadioBatch: !!radioBatch.current,
    setQueue: manualQueue,
    enqueue(item, next = false) {
      return enqueueBatch([item], { append: !next })
    },
    activeRaw: queue[index],
    restoreQueue(list, slot) {
      changeOrder(order.current.rebase(list, slot), false)
    },
    keepCurrent() {
      if (queue[index]) changeOrder(order.current.rebase([queue[index]], 0, () => index))
    },
    index,
    active,
    selected,
    sleep,
    setSleep,
    watchSelection() {
      const current = serial.current
      return () => serial.current === current && event.current.privacyScope === privacyScope
    },
    playMix(rows, deadline = null) {
      finiteQueue.current = rows
      setGoal(deadline)
      play(rows)
    },
    play,
    step,
    seek,
    get canSeek() {
      const end = seekLimit(native.current())
      return Number.isFinite(end) && end > 0
    },
    playing: direct?.playing ?? playing,
    privateTrack,
    toggle,
    loading: direct?.loading ?? loading,
    tag: direct ? 'WASAPI Direct' : tag === 'Своя версия' || tag === 'Файл' ? tr(tag) : tag,
    reportFormat({ url, label }) {
      if (engine.current.src === url) setTag(label)
    },
    elapsed: direct?.elapsed ?? elapsed,
    playbackTime,
    duration: direct?.duration ?? duration,
    wave,
    editQueue,
    volume: direct?.volume ?? volume,
    setVolume,
    toggleMute() {
      if (direct) return setVolume(direct.volume ? 0 : direct.beforeMute)
      setVolume(volume ? 0 : beforeMute)
    },
    repeat: queue === finiteQueue.current ? 0 : repeat,
    setRepeat(value) {
      finiteQueue.current = null
      order.current.setShuffle(shuffle)
      setGoal(null)
      setRepeat(value)
    },
    shuffle: queue === finiteQueue.current ? false : shuffle,
    setShuffle(value) {
      finiteQueue.current = null
      order.current.setShuffle(value)
      setGoal(null)
      setShuffle(value)
    },
    eq,
    setEq,
    history,
    journal,
    confirmReport(report) {
      setJournal((rows) => receipt(rows, report))
    },
    clearHistory() {
      listening.clear()
      setJournal([])
      setHistory([])
      setCounts({ played: 0, replaced: 0, failed: 0 })
    },
    counts,
  }
}
