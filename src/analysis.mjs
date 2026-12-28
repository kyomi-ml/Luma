export function analyse(samples, sr) {
  const hop = Math.round(sr / 100),
    frames = []
  for (let i = 0; i < samples.length; i += hop) {
    let energy = 0
    const end = Math.min(i + hop, samples.length)
    for (let j = i; j < end; j++) {
      const v = samples[j]
      energy += v * v
    }
    frames.push(Math.sqrt(energy / hop))
  }
  const onset = frames.map((x, i) => Math.max(0, x - (frames[i - 1] || 0)))
  let best = 0,
    bpm = 0
  for (let lag = 32; lag <= 96; lag++) {
    let score = 0
    for (let i = lag; i < onset.length; i++) score += onset[i] * onset[i - lag]
    if (score > best) {
      best = score
      bpm = Math.round((60 * sr) / hop / lag)
    }
  }
  const duration = samples.length / sr
  const edge = frames.findIndex((x) => x > 0.003),
    tail = frames.findLastIndex((x) => x > 0.003)
  const first = Math.max(0, (edge * hop) / sr - 0.1),
    last = tail < 0 ? duration : Math.min(duration, ((tail + 1) * hop) / sr + 0.12)
  const threshold = Math.max(0.012, (frames.reduce((n, x) => n + x, 0) / frames.length) * 0.58)
  const bodyStart = frames.findIndex((x) => x > threshold),
    bodyEnd = frames.findLastIndex((x) => x > threshold)
  const intro = (bodyStart * hop) / sr,
    outro = (bodyEnd * hop) / sr
  const chroma = new Float64Array(12),
    n = 2048
  for (let j = 0; j < Math.min(96, Math.floor(samples.length / n)); j++) {
    const offset = Math.floor(
      ((samples.length - n) * (j + 0.5)) / Math.min(96, Math.floor(samples.length / n)),
    )
    for (let midi = 40; midi < 85; midi++) {
      const c = 2 * Math.cos((2 * Math.PI * 440 * 2 ** ((midi - 69) / 12)) / sr)
      let a = 0,
        b = 0
      for (let k = 0; k < n; k++) {
        const next = samples[offset + k] + c * a - b
        b = a
        a = next
      }
      chroma[midi % 12] += Math.sqrt(Math.max(0, a * a + b * b - c * a * b))
    }
  }
  const profiles = [
    [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88],
    [6.33, 2.68, 3.52, 5.38, 2.6, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17],
  ]
  let score = 0,
    key = null
  profiles.forEach((p, m) => {
    const mean = p.reduce((a, b) => a + b) / 12
    const norm = Math.hypot(...p.map((v) => v - mean))
    for (let i = 0; i < 12; i++) {
      const fit = p.reduce((a, v, j) => a + (v - mean) * chroma[(i + j) % 12], 0) / norm
      if (fit > score) {
        key = i + 12 * m
        score = fit
      }
    }
  })
  return {
    duration,
    bpm,
    key,
    first,
    last,
    intro: intro - first > 6 && intro < duration * 0.32 ? intro : first,
    outro: last - outro > 6 && outro > duration * 0.68 ? outro : last,
  }
}
export const note = (k) =>
  k == null
    ? '—'
    : ['C', 'C♯', 'D', 'E♭', 'E', 'F', 'F♯', 'G', 'A♭', 'A', 'B♭', 'B'][k % 12] + (k >= 12 ? 'm' : '')
export const localRecording = (t) =>
  typeof t?.file === 'string' && /^[a-zA-Z0-9_-]{1,128}$/.test(t.file) &&
  t.id === 'local-' + t.file && !t.audio && !t.changed && !t.file.startsWith('cloud-')

// Persist only the content fingerprint of a local file, never a path,
// request URL, cloud token or catalogue identifier. Bump on meter changes.
export const marker = (t) => localRecording(t) && typeof t.digest === 'string' && /^[a-f0-9]{64}$/i.test(t.digest)
  ? 'pcm1:' + t.digest.toLowerCase()
  : [t.id, t.file, t.audio, t.seconds, t.digest].join('/')

export function validatedMeasurements(data) {
  const clean = {}
  if (!data || typeof data !== 'object' || Array.isArray(data)) return clean
  for (const [id, row] of Object.entries(data).slice(-128)) {
    if (!/^pcm1:[a-f0-9]{64}$/.test(id) || !row) continue
    const { duration, first, last, intro, outro, bpm, key, lufs, samplePeak, interPeak, rate } = row
    if (!Number.isFinite(duration) || duration <= 0 || duration > 86400 ||
        ![first, last, intro, outro].every((v) => Number.isFinite(v) && v >= 0 && v <= duration) ||
        first > intro || intro > outro || outro > last ||
        !Number.isInteger(bpm) || bpm < 0 || bpm > 300 ||
        !(key === null || (Number.isInteger(key) && key >= 0 && key < 24)) ||
        !(lufs === null || (Number.isFinite(lufs) && lufs >= -70 && lufs <= 30)) ||
        !Number.isFinite(samplePeak) || samplePeak < 0 || samplePeak > 16 ||
        !Number.isFinite(interPeak) || interPeak < samplePeak || interPeak > 20 ||
        !Number.isInteger(rate) || rate < 8000 || rate > 192000) continue
    clean[id] = { duration, first, last, intro, outro, bpm, key, lufs, samplePeak, interPeak, rate }
  }
  return clean
}
export function sequence(list, map) {
  const pool = [...list],
    out = []
  if (pool.length) out.push(pool.shift())
  while (pool.length) {
    const prev = map[marker(out.at(-1))]
    const fifths = (k) => ((k + (k >= 12 ? 3 : 0)) * 7) % 12
    function cost(row) {
      const cur = map[marker(row)]
      if (prev?.key == null || cur?.key == null) return 100
      const d = Math.abs(fifths(prev.key) - fifths(cur.key))
      return Math.min(d, 12 - d) + Math.min(2, Math.abs(cur.bpm - prev.bpm) / 30)
    }
    let index = 0
    for (let i = 1; i < pool.length; i++) if (cost(pool[i]) < cost(pool[index])) index = i
    out.push(pool.splice(index, 1)[0])
  }
  return out
}
