import { localRecording, marker, sequence, validatedMeasurements } from './analysis.mjs'
import { useState, useRef, useEffect, useLayoutEffect } from 'react'
import { engine, call } from './player'
import { soundText as say } from './soundProfiles.mjs'
import { keepsAlbumEdges } from './soundPlan.mjs'
import { storedValue, writer } from './storage.mjs'

const maxBytes = 120000000
const tooLarge = () => Error(say('Для длинной записи нужен локальный WAV PCM. Другие форматы ограничены 12 минутами и 120 МБ.',
  'Long recordings require a local PCM WAV. Other formats are limited to 12 minutes and 120 MB.'))
const unavailable = () => Error(say('Не удалось проанализировать запись', 'Could not analyse this recording'))

async function runWorker(data, signal, progress) {
  signal.throwIfAborted()
  const worker = new Worker(new URL('./analyse.worker.js', import.meta.url), { type: 'module' })
  let stop
  try {
    return await new Promise((ok, fail) => {
      stop = () => fail(signal.reason)
      signal.addEventListener('abort', stop, { once: true })
      worker.onmessage = ({ data }) => {
        if (data.failed) fail(unavailable())
        else if (data.progress !== undefined) progress(data.progress)
        else ok(data.result)
      }
      worker.onerror = worker.onmessageerror = () => fail(unavailable())
      worker.postMessage(data, data.channels?.map((row) => row.buffer) || [])
    })
  } finally {
    signal.removeEventListener('abort', stop)
    worker.terminate()
  }
}

async function limitedBytes(response) {
  if (!response.ok) throw unavailable()
  const length = Number(response.headers.get('content-length'))
  if (length > maxBytes) {
    await response.body?.cancel()
    throw tooLarge()
  }
  if (length > 0) return response.arrayBuffer()
  const reader = response.body.getReader()
  const chunks = []
  let bytes = 0
  for (;;) {
    const { value, done } = await reader.read()
    if (done) break
    bytes += value.byteLength
    if (bytes > maxBytes) {
      await reader.cancel()
      throw tooLarge()
    }
    chunks.push(value)
  }
  return new Blob(chunks).arrayBuffer()
}

async function readTrack(track, src, signal, progress) {
  const local = localRecording(track)
  if (local) {
    // Use the current profile's host endpoint, never a URL embedded in a
    // file or imported playlist. Raw range reads are only for own files.
    src = await call('fileUrl', track.file)
    if (!track.format || /wav|pcm|wave/i.test(track.format) || track.seconds > 720) {
      const result = await runWorker({ wave: src }, signal, progress)
      if (result) return result
    }
  }
  if (track.seconds > 720) throw tooLarge()
  if (!src)
    src = track.file
      ? await call('fileUrl', track.file)
      : (await call('stream', track.id, !!track.audio, track.quality || 'best')).url
  signal.throwIfAborted()
  const res = await fetch(src, { signal: AbortSignal.any([signal, AbortSignal.timeout(60000)]) })
  const bytes = await limitedBytes(res)
  signal.throwIfAborted()
  if (bytes.byteLength > maxBytes) throw tooLarge()
  const decoded = await new OfflineAudioContext(2, 1, 48000).decodeAudioData(bytes)
  signal.throwIfAborted()
  if (decoded.duration > 720.1 || decoded.numberOfChannels > 2) throw tooLarge()
  const channels = Array.from({ length: decoded.numberOfChannels }, (_, i) => decoded.getChannelData(i))
  return runWorker({ channels, rate: decoded.sampleRate }, signal, progress)
}
export function useAnalysis(p, settings, notice, resolve) {
  const privateSession = !!(settings.privateMode || p.privateTrack)
  const [initial] = useState(() => validatedMeasurements(storedValue('soundAnalysis', {})))
  const saved = useRef(initial)
  const [known, setKnown] = useState(() => privateSession ? {} : { ...initial }),
    [status, setStatus] = useState('')
  const abort = useRef(),
    cache = useRef(known),
    privateCache = useRef(privateSession),
    key = p.active && marker(p.active)
  const info = privateCache.current === privateSession ? known[key] : undefined
  const protect = keepsAlbumEdges(p.active, settings)
  const trim = !protect && (settings.skipSilence || settings.trimLong)
  const lufs = settings.normalize && settings.replayGain === 'lufs' && localRecording(p.active)
  function cancel() {
    abort.current?.abort()
    abort.current = null
    setStatus('')
  }
  async function analyse(queue = false) {
    if (abort.current || !p.active || !p.duration || p.loading || p.direct) return
    const task = (abort.current = new AbortController())
    const list = queue ? p.queue.slice(p.index, p.index + 24).map(resolve) : [p.active]
    let missed = 0
    try {
      for (const [i, t] of list.entries()) {
        const id = marker(t)
        if (cache.current[id]) continue
        const label = 'Анализ · ' + (i + 1) + ' / ' + list.length
        setStatus(label)
        try {
          const value = await readTrack(t, i === 0 && id === key ? engine.current.src : null, task.signal, (n) => {
            if (!task.signal.aborted && n % 5 === 0)
              setStatus(say('Анализ', 'Analyzing') + ' · ' + (i + 1) + ' / ' + list.length + ' · ' + n + '%')
          })
          if (task.signal.aborted) return
          const next = { ...cache.current, [id]: value }
          if (Object.keys(next).length > 128) delete next[Object.keys(next)[0]]
          cache.current = next
          setKnown(next)
          if (!privateSession && id.startsWith('pcm1:')) {
            saved.current = validatedMeasurements({ ...saved.current, [id]: value })
            writer.put({ soundAnalysis: saved.current })
          }
        } catch (e) {
          if (task.signal.aborted) return
          if (!queue) throw e
          missed++
        }
      }
      if (queue && !task.signal.aborted) {
        const order = sequence(list, cache.current)
        const sorted = order.map((t) => p.queue[p.index + list.indexOf(t)])
        p.setQueue((old) =>
          old === p.queue ? [...old.slice(0, p.index), ...sorted, ...old.slice(p.index + list.length)] : old,
        )
        notice(
          'Упорядочено по тональности · ' + (list.length - missed) + (missed ? ' · пропущено ' + missed : ''),
        )
      }
    } catch (e) {
      if (!task.signal.aborted) notice(e.message === tooLarge().message ? e.message : unavailable().message)
    } finally {
      if (task === abort.current) cancel()
    }
  }
  // Abort before another worker message can write to the old profile or
  // expose measurements across a private-mode transition.
  useLayoutEffect(() => {
    cancel()
    if (privateSession || privateCache.current) {
      privateCache.current = privateSession
      cache.current = privateSession ? {} : { ...saved.current }
      setKnown(cache.current)
    }
    return cancel
  }, [p.playId, key, privateSession, !!p.direct])
  useEffect(() => {
    if (p.duration && !p.loading && !p.direct && !info && (trim || lufs))
      analyse()
  }, [p.duration, p.loading, p.playId, key, !!p.direct, trim, lufs, privateSession])
  useEffect(() => {
    if (p.loading || p.direct) return
    engine.measurement(engine.current, info, settings.lufsTarget)
  }, [info, p.loading, p.playId, !!p.direct, settings.lufsTarget])
  useEffect(() => {
    if (!info || !p.duration || p.loading || p.direct || !trim) return
    const start = settings.trimLong ? info.intro : info.first
    if (start > 0.5 && engine.current.currentTime < start) p.seek(start)
  }, [info, p.playId, p.loading, !!p.direct, trim, settings.trimLong])
  p.analyses.current = privateCache.current === privateSession ? known : {}
  return { info, known, analyse, cancel, status }
}
