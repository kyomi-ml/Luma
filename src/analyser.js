import { marker, sequence } from './analysis.mjs'
import { useState, useRef, useEffect } from 'react'
import { engine, call } from './player'
async function readTrack(track, src, signal) {
  if (track.seconds > 720) throw Error('Для анализа выберите трек до 12 минут')
  if (!src)
    src = track.file
      ? await call('fileUrl', track.file)
      : (await call('stream', track.id, !!track.audio, track.quality || 'best')).url
  const res = await fetch(src, { signal })
  if (!res.ok || Number(res.headers.get('content-length')) > 120000000)
    throw Error('Запись недоступна или превышает 120 МБ')
  const bytes = await res.arrayBuffer()
  signal.throwIfAborted()
  const decoded = await new OfflineAudioContext(1, 1, 11025).decodeAudioData(bytes)
  signal.throwIfAborted()
  const samples = decoded.getChannelData(0).slice()
  if (decoded.numberOfChannels > 1) {
    const right = decoded.getChannelData(1)
    for (let i = 0; i < samples.length; i++) samples[i] = (samples[i] + right[i]) * 0.5
  }
  const worker = new Worker(new URL('./analyse.worker.js', import.meta.url), { type: 'module' })
  let stop
  try {
    return await new Promise((ok, fail) => {
      stop = () => fail(new Error('Анализ остановлен'))
      signal.addEventListener('abort', stop, { once: true })
      worker.onmessage = (e) => ok(e.data)
      worker.onerror = () => fail(Error('Не удалось проанализировать запись'))
      worker.postMessage({ samples, sr: decoded.sampleRate }, [samples.buffer])
    })
  } finally {
    signal.removeEventListener('abort', stop)
    worker.terminate()
  }
}
export function useAnalysis(p, settings, notice, resolve) {
  const [known, setKnown] = useState({}),
    [status, setStatus] = useState('')
  const abort = useRef(),
    cache = useRef({}),
    privateCache = useRef(false),
    key = p.active && marker(p.active)
  const info = known[key]
  function cancel() {
    abort.current?.abort()
    abort.current = null
    setStatus('')
  }
  async function analyse(queue = false) {
    if (abort.current || !p.active || !p.duration) return
    const task = (abort.current = new AbortController())
    const list = queue ? p.queue.slice(p.index, p.index + 24).map(resolve) : [p.active]
    let missed = 0
    try {
      for (const [i, t] of list.entries()) {
        const id = marker(t)
        if (cache.current[id]) continue
        setStatus('Анализ · ' + (i + 1) + ' / ' + list.length)
        try {
          const value = await readTrack(t, i === 0 ? engine.current.src : null, task.signal)
          if (task.signal.aborted) return
          if (Object.keys(cache.current).length >= 128) delete cache.current[Object.keys(cache.current)[0]]
          cache.current[id] = value
          setKnown({ ...cache.current })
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
      if (!task.signal.aborted) notice(e.message)
    } finally {
      if (task === abort.current) cancel()
    }
  }
  useEffect(() => {
    cancel()
    if (settings.privateMode || privateCache.current) {
      privateCache.current = !!settings.privateMode
      cache.current = {}
      setKnown({})
    }
    return cancel
  }, [p.playId, settings.privateMode])
  useEffect(() => {
    if (p.duration && !p.loading && !info && (settings.skipSilence || settings.trimLong || settings.waveform))
      analyse()
  }, [p.duration, p.loading, p.playId, settings.skipSilence, settings.trimLong, settings.waveform])
  useEffect(() => {
    if (!info || !p.duration || p.loading || (!settings.skipSilence && !settings.trimLong)) return
    const start = settings.trimLong ? info.intro : info.first
    if (start > 0.5 && engine.current.currentTime < start) p.seek(start)
  }, [info, p.playId, p.loading, settings.skipSilence, settings.trimLong])
  p.analyses.current = known
  return { info, known, analyse, cancel, status }
}
