import { useEffect, useRef, useState } from 'react'
import { engine, call } from './player'
const size = 343980,
  overlap = 22050,
  stride = size - overlap
const all = [1, 1, 1, 1]
export function useSeparation(p, notice) {
  const [progress, setProgress] = useState(null),
    [mix, setMix] = useState(null)
  const run = useRef(),
    audio = useRef()
  function release() {
    if (run.current) {
      run.current.abort()
      run.current = null
      call('cancelAI', 'split').catch(() => {})
    }
    audio.current?.dispose()
    audio.current = null
    setProgress(null)
    setMix(null)
  }
  useEffect(() => {
    release()
    return release
  }, [p.playId, p.active?.id, p.active?.audio, p.active?.file])
  async function split() {
    if (run.current || !p.active || !p.duration || p.loading) return
    const slot = engine.tracks.find((t) => t.audio === engine.current),
      url = slot.audio.src
    const task = new AbortController()
    run.current = task
    setProgress(0)
    try {
      if (p.duration > 360) throw Error('Для разделения выберите запись до 6 минут')
      const response = await fetch(url, { signal: task.signal })
      if (!response.ok || +response.headers.get('content-length') > 160000000)
        throw Error('Запись недоступна или превышает 160 МБ')
      const decoder = new OfflineAudioContext(2, 1, 44100)
      const buffer = await decoder.decodeAudioData(await response.arrayBuffer())
      const len = buffer.length
      if (len > 360 * 44100) throw Error('Слишком длинная запись')
      const channels = [buffer.getChannelData(0), buffer.getChannelData(buffer.numberOfChannels - 1)]
      const parts = []
      for (let offset = 0; offset < len; offset += stride) {
        if (run.current !== task) return
        const frame = new Float32Array(size * 2)
        channels.forEach((c, i) => frame.set(c.subarray(offset, offset + size), i * size))
        const data = await call('infer', 'split', frame)
        if (run.current !== task) return
        parts.push(data)
        setProgress(Math.min(100, Math.round(((offset + size) * 100) / len)))
        if (offset + size >= len) break
      }
      if (slot.audio.src !== url || engine.current !== slot.audio) throw Error('Запись сменилась')
      audio.current = createMixer(slot, parts, len)
      setMix(all)
    } catch (e) {
      if (!task.signal.aborted) notice(e.message)
    } finally {
      if (run.current === task) {
        run.current = null
        setProgress(null)
        await call('cancelAI', 'split')
      }
    }
  }
  function change(gains) {
    audio.current?.adjust(gains)
    setMix(gains)
  }
  return { progress, mix, change, split, release }
}

// Only the current and upcoming segments are expanded into Web Audio buffers.
function createMixer({ audio, fade, dry }, parts, len) {
  const { ctx } = engine
  const gains = Array.from({ length: 4 }, () => {
    const g = ctx.createGain()
    g.connect(fade)
    return g
  })
  let timer,
    sources = [],
    next = 0,
    base,
    enabled = false
  function stop() {
    clearInterval(timer)
    for (const node of sources) {
      node.onended = null
      node.stop()
      node.disconnect()
    }
    sources = []
  }
  function schedule() {
    const rate = audio.playbackRate
    const now = ctx.currentTime
    while (next < parts.length && (next * stride) / 44100 < audio.currentTime + 1.5) {
      const i = next++,
        dur = Math.min(size, len - i * stride)
      const offset = Math.max(0, (now - base) * rate - (i * stride) / 44100)
      if (offset >= dur / 44100) continue
      for (let k = 0; k < 4; k++) {
        const buffer = ctx.createBuffer(2, dur, 44100)
        for (let channel = 0; channel < 2; channel++) {
          const target = buffer.getChannelData(channel),
            start = (k * 2 + channel) * size
          for (let n = 0; n < dur; n++) {
            const factor =
              i > 0 && n < overlap
                ? n / overlap
                : i < parts.length - 1 && n >= stride
                  ? (size - n) / overlap
                  : 1
            target[n] = (parts[i][start + n] / 32768) * factor
          }
        }
        const node = ctx.createBufferSource()
        node.buffer = buffer
        node.playbackRate.value = rate
        node.connect(gains[k])
        node.onended = () => {
          node.disconnect()
          sources = sources.filter((x) => x !== node)
        }
        node.start(Math.max(now, base + (i * stride) / 44100 / rate), offset)
        sources.push(node)
      }
    }
  }
  function sync() {
    stop()
    if (!enabled || audio.paused || audio.seeking || audio !== engine.current) return
    next = Math.max(0, Math.floor((audio.currentTime * 44100 - overlap) / stride))
    base = ctx.currentTime - audio.currentTime / audio.playbackRate
    schedule()
    timer = setInterval(() => {
      if (Math.abs((ctx.currentTime - base) * audio.playbackRate - audio.currentTime) > 0.18) sync()
      else schedule()
    }, 400)
  }
  const events = {
    pause: stop,
    waiting: stop,
    seeking: stop,
    playing: sync,
    seeked: sync,
    ratechange: sync,
    emptied: stop,
  }
  for (const [name, fn] of Object.entries(events)) audio.addEventListener(name, fn)
  return {
    adjust(values) {
      const active = values.some((v) => v !== 1)
      values.forEach((v, i) => gains[i].gain.setTargetAtTime(v, ctx.currentTime, 0.015))
      if (active !== enabled) {
        enabled = active
        sync()
        dry.gain.setTargetAtTime(enabled ? 0 : 1, ctx.currentTime, 0.012)
      }
    },
    dispose() {
      stop()
      dry.gain.cancelScheduledValues(ctx.currentTime)
      dry.gain.value = 1
      gains.forEach((g) => g.disconnect())
      for (const [name, fn] of Object.entries(events)) audio.removeEventListener(name, fn)
    },
  }
}
