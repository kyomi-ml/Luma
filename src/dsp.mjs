import { graphic } from './equalizerGrid.mjs'
import { soundOptions } from './soundStage.mjs'
import { responseAt } from './peq.mjs'

export function levelMode(settings) {
  if (!settings.normalize) return 'off'
  return ['album', 'track', 'lufs'].includes(settings.replayGain) ? settings.replayGain : 'adaptive'
}

export function loudnessCorrection(measurement, target = -16) {
  const { lufs, samplePeak, interPeak } = measurement ?? {}
  if (!Number.isFinite(lufs) || !Number.isFinite(samplePeak) || samplePeak <= 0 ||
      !Number.isFinite(interPeak) || interPeak < samplePeak) return null
  const aim = Number.isFinite(target) && target >= -23 && target <= -10 ? target : -16
  const adjusted = 10 ** (Math.min(6, aim - lufs) / 20)
  return { source: 'lufs', gain: Math.min(adjusted, 10 ** (-1 / 20) / interPeak) }
}

// Tag correction and the adaptive meter are mutually exclusive. Never stack two normalizers.
export function correction(tags, mode) {
  if (mode !== 'track' && mode !== 'album') return null
  const order = mode === 'album' ? ['album', 'track'] : ['track']
  for (const source of order) {
    const tag = tags?.[source]
    if (!Number.isFinite(tag?.db) || Math.abs(tag.db) > 60) continue
    const peak = Number.isFinite(tag.peak) && tag.peak > 0 ? tag.peak : 0
    const gain = Math.min(10 ** (Math.min(tag.db, 6) / 20), peak ? 1 / peak : Infinity)
    return { source, gain }
  }
  return null
}

export const maxFilters = 6
// Short linear segments let a rapid skip interrupt an equal-power fade
// without overlapping setValueCurveAtTime events or restoring full gain.
export function crossfade(previous, next, start, duration, equalPower) {
  const level = previous.value
  for (const param of [previous, next]) param.cancelAndHoldAtTime(start)
  previous.setValueAtTime(level, start)
  next.setValueAtTime(0, start)
  const parts = equalPower ? 32 : 1
  for (let i = 1; i <= parts; i++) {
    const time = start + duration * i / parts
    const angle = Math.PI * i / (2 * parts)
    previous.linearRampToValueAtTime(i === parts ? 0 : level * Math.cos(angle), time)
    next.linearRampToValueAtTime(i === parts ? 1 : Math.sin(angle), time)
  }
}

export function filters(input) {
  if (!Array.isArray(input)) return []
  return input
    .slice(0, maxFilters)
    .filter(
      (f) =>
        Number.isFinite(f?.hz) &&
        f.hz >= 20 &&
        f.hz <= 20000 &&
        Number.isFinite(f.db) &&
        Math.abs(f.db) <= 12 &&
        Number.isFinite(f.q) &&
        f.q >= 0.1 &&
        f.q <= 12,
    )
    .map(({ hz, db, q, enabled }) => (enabled === false ? { hz, db, q, enabled } : { hz, db, q }))
}

// Neighbouring graphic bands overlap. Sample their combined positive
// response at the centres and logarithmic midpoints instead of assuming
// that at most one band is active. Cuts cannot reduce the safety margin.
function graphicHeadroom(hz, gains, q, sampleRate) {
  const positive = hz.map((f, i) => ({ hz: f, db: gains[i], q })).filter((b) => b.db > 0)
  if (positive.length < 2) return positive[0]?.db || 0
  let peak = 0
  for (let i = 0; i < positive.length; i++) {
    const f = positive[i].hz
    peak = Math.max(peak, responseAt(positive, sampleRate, f))
    if (i > 0) peak = Math.max(peak, responseAt(positive, sampleRate, Math.sqrt(f * positive[i - 1].hz)))
  }
  return Math.ceil(peak * 10) / 10
}

export function eqPlan(eq, sampleRate) {
  const grid = graphic(eq)
  const hz = grid.hz.filter((v) => v < sampleRate / 2)
  const gains = grid.gains.slice(0, hz.length)
  const bands = filters(eq.peq).filter((f) => f.hz < sampleRate / 2)
  // Keep the same preamp on both sides of a comparison. Bypassing a positive
  // filter must not raise unrelated frequencies by the size of its boost.
  const peq = eq.peqBypass === true ? [] : bands.filter((f) => f.enabled !== false)
  const bass = Number.isFinite(eq.bass) ? Math.min(12, Math.max(0, eq.bass)) : 0
  const treble = eq.effect === 'Высокие частоты' ? soundOptions(eq).treble : 0
  const headroom = bass + treble + graphicHeadroom(hz, gains, grid.q, sampleRate) +
    bands.reduce((n, f) => n + Math.max(0, f.db), 0)
  const recommended = headroom ? -headroom : 0
  const manual = !eq.auto && Number.isFinite(eq.preamp) && Math.abs(eq.preamp) <= 12
  return { gains, hz, q: grid.q, bass, bands, peq, recommended, preamp: manual ? eq.preamp : recommended }
}
