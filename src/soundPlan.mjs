import { localRecording, marker } from './analysis.mjs'

// A remembered volume belongs to a physical output, never to its localized display name.
export function outputLevel(settings, device, volume, mutedLevel) {
  const enabled = settings.outputs?.[device?.id] ?? settings.outputs?.[device?.name]
  const saved = device?.id && enabled !== undefined && settings.outputSound?.[device.id]
  const valid = (v) => Number.isFinite(v) && v > 0 && v <= 1
  const previous = valid(volume) ? volume : valid(mutedLevel) ? mutedLevel : 0.25
  const last = device?.id && device.id === settings.lastSoundOutput
  const level = valid(saved?.volume) ? saved.volume : last ? previous : Math.min(previous, 0.25)
  return { volume: volume === 0 ? 0 : level, beforeMute: level }
}

export function deviceEq(saved, fallback) {
  const eq = saved?.eq
  return [6, 12].includes(eq?.bands) &&
    Array.isArray(eq.gains) &&
    eq.gains.length === 12 &&
    eq.gains.every((v) => Number.isFinite(v) && Math.abs(v) <= 12)
    ? eq
    : fallback
}

// Follow the programme level over several seconds. A quiet gap must never increase gain.
// The per-channel peak cap applies to observed samples, not to the subsequent effects chain.
export function measureLevel(channels, previous = null) {
  let sum = 0,
    peak = 0,
    count = 0
  for (const data of channels) {
    for (let i = 0; i < data.length; i++) {
      const v = data[i]
      sum += v * v
      peak = Math.max(peak, Math.abs(v))
    }
    count += data.length
  }
  const power = sum / count
  if (!Number.isFinite(power) || power < 0.000025) return previous
  const slow = previous ? previous.power * 0.96 + power * 0.04 : power
  const ceiling = Math.max(peak, (previous?.peak || 0) * 0.985)
  const gain = Math.min(2, 0.88 / ceiling, 0.126 / Math.sqrt(slow))
  return { power: slow, peak: ceiling, gain }
}

export const playRate = (s) => (s.slowed ? 0.8 : Math.max(0.5, Math.min(2, Number(s.rate) || 1)))
export function tempo(t, analyses) {
  const n = Number(t.bpm) || analyses?.[marker(t)]?.bpm
  return Number.isFinite(n) && n >= 30 && n <= 300 ? n : 0
}

export function sameAlbum(a, b) {
  if (!a || !b || a.id === b.id) return false
  if (a.albumId && b.albumId) return String(a.albumId) === String(b.albumId)
  return !!a.album && a.album === b.album && !!a.artist && a.artist === b.artist
}

// Only verified local file handles can use PCM byte ranges. Actual format and
// sample rate are checked against the file header before scheduling any audio.
export function albumPair(left, right, settings) {
  const wav = t => localRecording(t) && /^WAV(?:E)?(?:\s|$)/i.test(t.format)
  return !!(settings.gapless || settings.adaptiveTransition) && playRate(settings) === 1 &&
    wav(left) && wav(right) && sameAlbum(left, right) &&
    (!(settings.trimLong || settings.skipSilence) || (keepsAlbumEdges(left, settings) && keepsAlbumEdges(right, settings)))
}

export function albumEdgeKey(track) {
  if (track?.albumId) return 'id:' + String(track.albumId)
  return track?.album && track.artist ? JSON.stringify([track.artist, track.album]) : ''
}

export function keepsAlbumEdges(track, settings) {
  const key = albumEdgeKey(track)
  return !!key && Array.isArray(settings.keepAlbumEdges) && settings.keepAlbumEdges.includes(key)
}

export function mediaWindow(t, s, analyses) {
  const length = Number.isFinite(t?.seconds) && t.seconds > 0 ? t.seconds : 0
  const data = (s.trimLong || s.skipSilence) && !keepsAlbumEdges(t, s) && analyses?.[marker(t)]
  const from = s.trimLong ? data?.intro : data?.first
  const to = s.trimLong ? data?.outro : data?.last
  const start = from > 0.5 && from < length ? from : 0
  const end = to > start && to < length && length > 8 ? to : length
  return { start, end, seconds: (end - start) / playRate(s) }
}

// Seconds on the wall clock, shared between the queue planner and actual audio transport.
export function transitionSeconds(s, left, right, analyses, beatFade = 5) {
  if (!left || !right || (left.seconds > 0 && left.seconds <= 8)) return 0
  if ((s.gapless || s.adaptiveTransition) && sameAlbum(left, right)) return 0
  const fade = Math.max(0, Math.min(8, Number(s.fade) || 0))
  let overlap = s.autoDJ ? beatFade : s.gapless ? Math.max(0.38, fade) : fade
  if (s.adaptiveTransition) {
    const a = tempo(left, analyses),
      b = tempo(right, analyses)
    const beats = a && b && Math.abs(a - b) > Math.min(a, b) * 0.15 ? 2 : 8
    overlap = a || b ? (beats * 60) / ((a || b) * playRate(s)) : overlap || 2
  }
  if (!overlap) return 0
  for (const t of [left, right]) {
    const length = mediaWindow(t, s, analyses).seconds
    if (length) overlap = Math.min(length / 3, overlap)
  }
  return Math.min(8, overlap)
}
