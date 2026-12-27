import './host'
import { createListening } from './listening.mjs'
import { directTransport } from './directTransport.mjs'
import { tr } from './uiText.mjs'
import { writer, storedValue } from './storage.mjs'
import { useEffect, useMemo, useRef, useState } from 'react'
import { catalogVersion, fresh, fingerprint } from './library.mjs'
import { audioEngine, defaultEQ } from './audio'
import { deviceEq, outputLevel, playRate, transitionSeconds } from './soundPlan.mjs'
import { levelMode } from './dsp.mjs'
import { replan } from './mix.mjs'
import { markSkipped } from './insights.mjs'
import { addManual, continuationSource, continueQueue, moveQueue, planContinuation } from './queuePlan.mjs'
export const { call } = window.music
export const engine = audioEngine()
export const clock = (s) =>
  Number.isFinite(s) ? Math.floor(s / 60) + ':' + String(Math.floor(s % 60)).padStart(2, '0') : '0:00'
export const unique = (rows) => [...new Map(rows.map((x) => [x.id, x])).values()]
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
  const [listening] = useState(() => createListening(writer.put))
  const latestStart = useRef(null)
  useEffect(() => {
    if (settings.privateMode) {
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
  const [playId, setPlayId] = useState(0)
  const [playing, setPlaying] = useState(false)
  const [tag, setTag] = useState('')
  const [loading, setLoading] = useState(false)
  const [elapsed, setElapsed] = useState(0)
  const [duration, setDuration] = useState(0)
  const [wave, setWave] = useState(false)
  const [sleep, setSleep] = useState(null)
  const finiteQueue = useRef(null)
  const [goal, setGoal] = useState(null)
  useEffect(() => {
    if (typeof sleep !== 'number') return
    const handle = setTimeout(
      () => {
        setSleep(null)
        const current = event.current
        if (current.playing || current.loading) current.toggle()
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
  function directUpdate(state) {
    setDirect(state)
    if (!state.playing) return listening.pause()
    if (!nativeStarted.current) {
      nativeStarted.current = true
      if (!settings.privateMode && !privateTrack) {
        listening.begin(state.track.id, 'WASAPI Direct')
        record(state.track, 'WASAPI Direct')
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
    if (reason === 'lost') notice(tr('WASAPI Direct остановлен. Проверьте устройство вывода.'))
    if (reason === 'ended') notice(tr('Запись завершена. WASAPI Direct отключён.'))
  }
  function startDirect() {
    if (!active?.file || loading || goal || !device?.id || native.current() || engine.diagnostics()?.output) return
    serial.current++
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
  ])
  useEffect(() => {
    let valid = true
    prepared.current = null
    if (
      !playing ||
      !(settings.gapless || settings.adaptiveTransition) ||
      ((shuffle || repeat === 2) && finiteQueue.current !== queue) ||
      !queue[index + 1]
    )
      return
    const next = resolve(queue[index + 1])
    const timer = setTimeout(
      async () => {
        try {
          const source = next.file
            ? { url: await call('fileUrl', next.file), tag: next.format || 'Файл' }
            : await call('stream', next.id, !!next.audio, next.quality || settings.quality)
          if (valid) {
            prepared.current = { id: next.id, file: next.file, audio: next.audio, quality: next.quality, source }
            engine.prepare(source.url)
          }
        } catch {}
      },
      Math.max(500, ((duration - elapsed - 12) * 1000) / (settings.slowed ? 0.8 : settings.rate)),
    )
    return () => {
      valid = false
      clearTimeout(timer)
    }
  }, [
    playId,
    playing,
    duration,
    index,
    shuffle,
    repeat,
    queue,
    settings.gapless,
    settings.adaptiveTransition,
    settings.slowed,
    settings.quality,
    settings.rate,
  ])
  useEffect(() => engine.volume(volume), [volume])
  useEffect(
    () => engine.configure(settings.slowed ? { ...adjusted, effect: 'Реверберация' } : adjusted),
    [eq, settings.slowed, profile],
  )
  const rate = playRate(settings)
  const normalization = levelMode(settings)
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
    engine.current.playbackRate = rate
    engine.current.preservesPitch = !settings.slowed
  }, [rate, settings.slowed])
  function record(t, source, failed = false) {
    if (event.current.settings.privateMode || settings.privateMode) return
    if (!failed) {
      const row = { title: t.title, artist: t.artist, at: Date.now(), skipped: false }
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
  const interrupted = useRef(null)
  async function play(list, i = 0, radio = false, transition = false, { at, reconnect = false } = {}) {
    if (!list[i]) return
    if (native.current()) {
      native.stop()
      if (transition) return
    }
    if (list !== finiteQueue.current) {
      finiteQueue.current = null
      setGoal(null)
    }
    if (sleep === 'track' && list[i].id !== active?.id) setSleep(null)
    const key = ++serial.current
    // Starting at a position received from another PC is a new local listen.
    // Only the same interrupted transport may resume an existing interval.
    if (!reconnect) listening.end()
    setPlayId(key)
    proposal.current = null
    suggest(null)
    lastStart.current = null
    const requestedTrack = resolve(list[i])
    let t = requestedTrack
    setLoop({})
    analysis.current = null
    const startAt =
      at != null
        ? at
        : list === queue &&
            i === index &&
            resume.current?.id === t.id &&
            !settings.privateMode &&
            settings.resume !== false
          ? resume.current.time
          : 0
    resume.current = null
    point.current = startAt ? { id: t.id, time: startAt } : null
    markPrivate(!!settings.privateMode || (reconnect && privateTrack))
    setQueue(list)
    setIndex(i)
    setWave(radio)
    setLoading(true)
    setTag('')
    setElapsed(0)
    setDuration(0)
    if (!transition) {
      engine.pause()
      setPlaying(false)
    }
    let source
    try {
      const warm = prepared.current
      if (transition && warm?.id === t.id && warm.file === t.file && warm.audio === t.audio && warm.quality === t.quality)
        source = warm.source
      let quality = t.quality || settings.quality
      let message = ''
      // A lookup can fail before a URL is returned or the media element can
      // reject the URL. Only retry each alternative once, in the same order.
      for (;;) {
        try {
          source ??= t.file
            ? { url: await call('fileUrl', t.file), tag: t.format || (t.changed ? 'Своя версия' : 'Файл') }
            : await call('stream', t.id, !!t.audio, quality)
          if (serial.current !== key) return
          // The service may already have returned catalogue audio if the
          // alternative disappeared from its index since this queue was saved.
          if (t.audio && source.tag !== 'Оригинал') t = catalogVersion(list[i])
          setTag(source.tag)
          await engine.load(
            source.url,
            transition && !message ? transitionSeconds(settings, active, t, analyses.current, djFade.current) : 0,
            rate,
            settings.slowed,
            settings.autoDJ || settings.adaptiveTransition,
            t.file ? t.replayGain : null,
          )
          break
        } catch (e) {
          if (serial.current !== key || t.file) throw e
          if (t.audio) {
            t = catalogVersion(list[i])
            quality = t.quality || settings.quality
            message = 'Оригинал недоступен. Играет версия Яндекса.'
          } else if (source?.preferred && quality !== 320) {
            quality = 320
            message ||= 'Выбрано следующее доступное качество.'
          } else throw e
          source = null
        }
      }
      if (serial.current !== key) return
      if (requestedTrack.audio && !t.audio) setCatalogPlay(key)
      if (message) notice(message)
      setDuration(Number.isFinite(engine.current.duration) ? engine.current.duration : t.seconds || 0)
      if (startAt > 0 && startAt < engine.current.duration - 1) engine.current.currentTime = startAt
      startedSource.current = { file: requestedTrack.file, audio: requestedTrack.audio }
      lastStart.current = t.id
      setPlaying(true)
      if (reconnect) listening.resume()
      else {
        if (!settings.privateMode && !event.current.settings.privateMode) listening.begin(t.id, source.tag)
        record(t, source.tag)
      }
      if (navigator.mediaSession) {
        navigator.mediaSession.metadata = new MediaMetadata({
          title: t.title,
          artist: t.artist,
          album: t.album || '',
          artwork: t.cover ? [{ src: t.cover }] : [],
        })
      }
    } catch (e) {
      if (key === serial.current) {
        engine.pause()
        setPlaying(false)
        setTag('Ошибка')
        record(t, 'Ошибка', true)
        notice(
          e.message.includes('Unsupported') || e.name === 'NotSupportedError'
            ? 'Не удалось воспроизвести запись'
            : e.message,
        )
      }
    } finally {
      if (key === serial.current) setLoading(false)
    }
  }
  async function toggle() {
    const current = native.current()
    if (current) {
      if (current.loading) return native.stop()
      return native.command(current.playing ? 'pause' : 'play')
    }
    if (loading) {
      serial.current++
      engine.pause()
      setLoading(false)
      setPlaying(false)
      return
    }
    if (playing) {
      serial.current++
      engine.pause()
      setPlaying(false)
      return
    }
    if (!active) return play(chart)
    if (lastStart.current !== active.id || engine.current.error || engine.current.ended)
      return play(queue, index, wave)
    await engine.ctx.resume()
    engine.current.play().catch(() => play(queue, index, wave))
  }
  // Proposals are transient until played. Removing one never rewrites the user's queue.
  const proposal = useRef(null)
  const [suggested, suggest] = useState(null)
  const atEnd = queue.length > 0 && index === queue.length - 1
  const source = continuationSource(active, settings, wave)
  const local = source === 'library'
  const offerKey = useMemo(
    () => ({ source }),
    [playId, source, settings.noRepeat, settings.privateMode, local && files, local && queue, source === 'catalog' && chart],
  )
  const canSuggest =
    atEnd && source !== 'stop' && !repeat && !shuffle && queue !== finiteQueue.current && sleep !== 'track'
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
    if (delta < 0 && (output?.elapsed ?? elapsed) > 4) return seek(0)
    // Both stopping Direct and awaiting a continuation can change the current
    // transport. Capture the outgoing session now, commit only on a real move.
    const started = output ? nativeStarted.current : lastStart.current
    const remaining = output ? output.duration - output.elapsed : duration - engine.current.currentTime
    const skipped =
      !automatic && delta > 0 && !privateTrack && !settings.privateMode && started && remaining > 3
        ? latestStart.current
        : null
    if (output) native.stop()
    if (automatic && sleep === 'track') {
      setSleep(null)
      setPlaying(false)
      notice('Таймер сна завершён')
      return
    }
    if (!queue.length) return play(chart)
    if (delta > 0 && finiteQueue.current === queue && index === queue.length - 1) {
      if (!automatic) return notice('Конец микса')
      setGoal(null)
      setPlaying(false)
      notice('Микс завершён')
      return
    }
    if (automatic && repeat === 2 && queue !== finiteQueue.current) return play(queue, index, wave)
    let target = index + delta
    if (
      shuffle &&
      queue !== finiteQueue.current &&
      queue.length > 1 &&
      delta > 0 &&
      !queue[target]?.queuedByHand
    )
      target = (index + 1 + Math.floor(Math.random() * (queue.length - 1))) % queue.length
    if (automatic && settings.noRepeat && wave && queue !== finiteQueue.current) {
      const available = new Set(fresh(queue, journal, settings.noRepeat).map(fingerprint))
      while (
        target < queue.length &&
        !queue[target].queuedByHand &&
        !available.has(fingerprint(queue[target]))
      )
        target++
    }
    const markSkip = () => {
      if (skipped && latestStart.current === skipped) setJournal((j) => markSkipped(j, skipped))
    }
    if ((target >= 0 && target < queue.length) || (repeat === 1 && queue.length > 1)) markSkip()
    if (target >= 0 && target < queue.length) return play(queue, target, wave, automatic)
    if (delta < 0 || repeat === 1) return play(queue, delta < 0 ? queue.length - 1 : 0, wave, automatic)
    if (source !== 'stop') {
      const key = ++serial.current
      setLoading(true)
      const offer = nextOffer()
      await offer.task
      if (serial.current !== key) return
      setLoading(false)
      const live = event.current
      if (live.offerKey !== offerKey || live.queue[live.index]?.id !== queue[index]?.id) return
      const next = continueQueue(live.queue, live.index, offer.rows, offer.reason, live.queue !== queue)
      if (next) {
        markSkip()
        return play(next.queue, next.index, wave, automatic)
      }
    }
    if (!automatic) notice('Конец очереди')
  }
  function seek(t) {
    if (native.current()) return native.command('seek', t)
    const end = Number.isFinite(engine.current.duration) ? engine.current.duration : duration
    if (!end) return
    engine.current.currentTime = Math.max(0, Math.min(t, end))
    setElapsed(engine.current.currentTime)
    window.dispatchEvent(new Event('checkpoint'))
  }
  function manualQueue(update) {
    const current = event.current.queue
    const next = typeof update === 'function' ? update(current) : update
    if (next === current) return
    if (finiteQueue.current === current) {
      finiteQueue.current = next
      setGoal((g) => g && { ...g, pool: [], edited: true })
    }
    setQueue(next)
  }
  function editQueue(from, to) {
    const next = moveQueue(queue, index, from, to)
    if (!next) return
    setIndex(next.index)
    manualQueue(next.queue)
  }
  event.current = {
    directUpdate,
    directExit,
    offerKey,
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
    playing: direct?.playing ?? playing,
  }
  useEffect(() => {
    const session = navigator.mediaSession
    const handlers = {
      play: () => {
        if (!event.current.playing) event.current.toggle()
      },
      pause: () => {
        if (event.current.playing) event.current.toggle()
      },
      previoustrack: () => event.current.step(-1),
      nexttrack: () => event.current.step(),
      seekto: (d) => event.current.seek(d.seekTime),
    }
    for (const [name, fn] of Object.entries(handlers)) session?.setActionHandler(name, fn)
    for (const { audio } of engine.tracks) {
      audio.onplaying = () => {
        if (native.current()) return audio.pause()
        if (audio === engine.current && !audio.paused) {
          listening.resume()
          setPlaying(true)
        }
      }
      audio.onwaiting = audio.onseeking = () => {
        if (native.current()) return
        if (audio === engine.current) listening.pause()
      }
      audio.onseeked = () => {
        if (native.current()) return
        if (audio === engine.current && !audio.paused && audio.readyState >= 3) listening.resume()
      }
      audio.onpause = () => {
        if (native.current()) return
        if (audio === engine.current && audio.paused) {
          listening.pause()
          setPlaying(false)
        }
      }
      audio.ondurationchange = () => {
        if (native.current()) return
        if (audio === engine.current && Number.isFinite(audio.duration)) setDuration(audio.duration)
      }
      audio.ontimeupdate = () => {
        if (native.current()) return
        if (audio !== engine.current) return
        const e = event.current
        setElapsed(audio.currentTime)
        const end = Number.isFinite(audio.duration) ? audio.duration : e.duration
        const info = analysis.current
        const trim = info && (e.settings.trimLong ? info.outro : e.settings.skipSilence ? info.last : 0)
        const next = e.queue[e.index + 1]
        if (
          trim &&
          !next &&
          finiteQueue.current === e.queue &&
          audio.currentTime >= trim &&
          !audio.paused &&
          !e.loading &&
          !e.loop.b &&
          lastStart.current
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
          e.index + 1 < e.queue.length &&
          lastStart.current
        ) {
          e.step(1, true)
        }
      }
      audio.onended = () => {
        if (native.current()) return
        if (audio === engine.current && !event.current.loading && lastStart.current)
          event.current.step(1, true)
      }
    }
    return () => {
      // Discard delayed stream responses from a profile that has been closed.
      serial.current++
      engine.pause()
      if (session) session.metadata = null
      for (const name of Object.keys(handlers)) session?.setActionHandler(name, null)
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
    playId,
    disconnect() {
      if (native.current()) return native.stop('lost')
      prepared.current = null
      if (!active || interrupted.current || (!playing && !loading && !lastStart.current)) return
      const time = playbackTime()
      interrupted.current = { key: ++serial.current, id: active.id, time, autoplay: playing }
      window.dispatchEvent(new Event('checkpoint'))
      listening.pause()
      engine.pause()
      setLoading(false)
      setPlaying(false)
      lastStart.current = null
      resume.current = { id: active.id, time }
    },
    reconnect() {
      const old = interrupted.current
      interrupted.current = null
      if (old && old.key === serial.current && old.id === active?.id && old.autoplay)
        play(queue, index, wave, false, { at: old.time, reconnect: true })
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
    queue,
    setQueue: manualQueue,
    enqueue(item, next = false) {
      manualQueue(addManual(queue, index, item, next))
    },
    activeRaw: queue[index],
    restoreQueue(list, slot) {
      manualQueue(list)
      setIndex(slot)
    },
    keepCurrent() {
      manualQueue([queue[index]])
      setIndex(0)
    },
    index,
    active,
    selected,
    sleep,
    setSleep,
    watchSelection() {
      const current = serial.current
      return () => serial.current === current
    },
    playMix(rows, deadline = null) {
      finiteQueue.current = rows
      setGoal(deadline)
      play(rows)
    },
    play,
    step,
    seek,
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
      setGoal(null)
      setRepeat(value)
    },
    shuffle: queue === finiteQueue.current ? false : shuffle,
    setShuffle(value) {
      finiteQueue.current = null
      setGoal(null)
      setShuffle(value)
    },
    eq,
    setEq,
    history,
    journal,
    clearHistory() {
      listening.clear()
      setJournal([])
      setHistory([])
      setCounts({ played: 0, replaced: 0, failed: 0 })
    },
    counts,
  }
}
