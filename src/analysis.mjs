export function analyse(samples, sr) {
  const hop = Math.round(sr / 100),
    frames = [],
    peaks = Array(220).fill(0)
  for (let i = 0; i < samples.length; i += hop) {
    let energy = 0,
      peak = 0
    const end = Math.min(i + hop, samples.length)
    for (let j = i; j < end; j++) {
      const v = samples[j]
      energy += v * v
      peak = Math.max(peak, Math.abs(v))
    }
    frames.push(Math.sqrt(energy / hop))
    const bin = Math.floor((i * peaks.length) / samples.length)
    peaks[bin] = Math.max(peaks[bin], Math.round(100 * peak))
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
    peaks,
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
export const marker = (t) => [t.id, t.file, t.audio, t.seconds].join('/')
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
export function transcribe(text) {
  const digraph = {
    tion: 'шн',
    igh: 'ай',
    sh: 'ш',
    ch: 'ч',
    th: 'з',
    ph: 'ф',
    ck: 'к',
    ee: 'и',
    oo: 'у',
    ow: 'оу',
    ou: 'ау',
    ay: 'эй',
    ai: 'эй',
    qu: 'кв',
    wh: 'у',
    ng: 'нг',
    you: 'ю',
    love: 'лав',
    the: 'зэ',
    my: 'май',
    music: 'мьюзик',
    hello: 'хэлоу',
    night: 'найт',
    light: 'лайт',
    me: 'ми',
  }
  const letters = [
    'э',
    'б',
    'к',
    'д',
    'е',
    'ф',
    'г',
    'х',
    'и',
    'дж',
    'к',
    'л',
    'м',
    'н',
    'о',
    'п',
    'к',
    'р',
    'с',
    'т',
    'а',
    'в',
    'у',
    'кс',
    'й',
    'з',
  ]
  return text
    .toLowerCase()
    .replace(
      /[a-z]+/g,
      (w) =>
        digraph[w] ||
        w.replace(
          /tion|igh|sh|ch|th|ph|ck|ee|oo|ow|ou|ay|ai|qu|wh|ng|[a-z]/g,
          (k) => digraph[k] || letters[k.charCodeAt(0) - 97],
        ),
    )
}
