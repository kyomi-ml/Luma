export function levelMode(settings) {
  if (!settings.normalize) return 'off'
  return ['album', 'track'].includes(settings.replayGain) ? settings.replayGain : 'adaptive'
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
    .map(({ hz, db, q }) => ({ hz, db, q }))
}

export function eqPlan(eq, sampleRate) {
  const gains = eq.gains.filter((_, i) => eq.bands === 12 || i % 2 === 0)
  const peq = filters(eq.peq).filter((f) => f.hz < sampleRate / 2)
  const headroom = Math.max(0, ...gains) + peq.reduce((n, f) => n + Math.max(0, f.db), 0)
  return { gains, peq, preamp: eq.auto ? -headroom : eq.preamp }
}
