import { marker } from './analysis.mjs'
import { previewStart } from './discoveryPlan.mjs'
import { bounded } from './transportPlan.mjs'

// Use a single disposable media element for the current card. Metadata pages
// never ask for media URLs. Superseded streams can't take over a newer card.
export function discoveryAudio(request, notify) {
  let audio,
    pending,
    stalled,
    completed = false
  let level = 0,
    speed = 1
  function adjust(volume, rate) {
    level = Number.isFinite(volume) ? Math.min(1, Math.max(0, volume)) : 0
    speed = Number.isFinite(rate) ? Math.min(2, Math.max(0.5, rate)) : 1
    if (audio) {
      audio.volume = level
      audio.playbackRate = speed
    }
  }
  function stop() {
    pending?.abort()
    pending = null
    clearTimeout(stalled)
    if (audio) {
      audio.onended = audio.ontimeupdate = audio.onerror = audio.onwaiting = audio.onplaying = null
      audio.pause()
      audio.removeAttribute('src')
      audio.load()
      audio = null
    }
    completed = false
  }
  function failed() {
    stop()
    notify('offline')
  }
  function pause() {
    clearTimeout(stalled)
    if (!audio || pending) stop()
    else audio.pause()
    notify('paused')
  }
  async function play(track, quality, analyses, full = false, resume = false) {
    if (!resume || completed || !audio) stop()
    const task = new AbortController()
    pending = task
    notify('loading')
    try {
      if (!audio) {
        const url = await bounded(task.signal, async () =>
          track.file
            ? request('fileUrl', track.file)
            : (await request('stream', track.id, !!track.audio, track.quality || quality)).url,
        )
        task.signal.throwIfAborted()
        const media = (audio = new Audio())
        media.preload = 'metadata'
        adjust(level, speed)
        const start = full ? 0 : previewStart(track.seconds, analyses[marker(track)])
        const end = () => {
          if (audio !== media) return
          clearTimeout(stalled)
          media.pause()
          completed = true
          notify('finished')
        }
        media.onerror = () => {
          if (audio === media) failed()
        }
        media.onended = end
        media.ontimeupdate = () => {
          if (!full && !completed && media.currentTime >= start + 30) end()
        }
        media.onwaiting = () => {
          if (media.paused || media !== audio) return
          notify('loading')
          clearTimeout(stalled)
          stalled = setTimeout(failed, 15000)
        }
        media.onplaying = () => {
          if (media.paused || media !== audio) return
          clearTimeout(stalled)
          notify('playing')
        }
        media.src = url
        if (start) media.currentTime = start
      }
      await bounded(task.signal, () => audio.play())
    } catch {
      if (!task.signal.aborted) failed()
    } finally {
      if (pending === task) pending = null
    }
  }
  return { play, pause, adjust, stop }
}
