import { normalize } from './library.mjs'
import { mediaWindow, playRate, tempo, transitionSeconds } from './soundPlan.mjs'

export function deadlineAt(time, now = Date.now()) {
  if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(time)) return null
  const [hours, minutes] = time.split(':').map(Number)
  const target = new Date(now)
  target.setHours(hours, minutes, 0, 0)
  if (target <= now) target.setDate(target.getDate() + 1)
  return +target
}

export function genres(t) {
  return [t.genre, t.genres]
    .flat()
    .filter((v) => typeof v === 'string')
    .flatMap((v) => v.split(/[;,]/))
    .map((v) => v.trim())
    .filter(Boolean)
}

function moodOf(t, bpm) {
  const hints = normalize([t.mood, t.genre, t.title, t.album].join(' '))
  if (/спокой|медлен|тихи|чилл|релакс|эмбиент|ambient|chill|quiet|calm|lo fi|lofi|sleep|relax/.test(hints))
    return 'Спокойное'
  if (/энерг|бодр|танц|драйв|dance|workout|energetic|hardcore|party/.test(hints)) return 'Бодрое'
  if (bpm) return bpm < 100 ? 'Спокойное' : bpm < 125 ? 'Ровное' : 'Бодрое'
  return /ровное|steady|neutral/.test(hints) ? 'Ровное' : ''
}

// Count tracks recovered by relaxing just one criterion. Do not silently relax the user's choices.
export function filterMix(input, options = {}, analyses) {
  const { mood, genre, minBpm, maxBpm, maxMinutes, recent } = options
  const rows = [],
    rejected = new Map()
  for (const t of input) {
    if (!t?.id || t.unavailable || !Number.isFinite(t.seconds) || t.seconds < 1) continue
    const reasons = []
    if (recent?.has(t.id)) reasons.push('разрешите недавние треки')
    if (genre && !genres(t).includes(genre)) reasons.push('выберите любой жанр')
    if (maxMinutes && t.seconds > maxMinutes * 60) reasons.push('увеличьте длину одного трека')
    if (mood || minBpm || maxBpm) {
      const bpm = tempo(t, analyses)
      if (mood && moodOf(t, bpm) !== mood) reasons.push('выберите любое настроение')
      if ((minBpm || maxBpm) && (!bpm || bpm < minBpm || (maxBpm && bpm > maxBpm)))
        reasons.push('расширьте диапазон BPM')
    }
    if (!reasons.length) rows.push(t)
    else if (reasons.length === 1) rejected.set(reasons[0], (rejected.get(reasons[0]) || 0) + 1)
  }
  const [best] = [...rejected].sort((a, b) => b[1] - a[1])
  return {
    rows,
    hint: best ? best[0] + ' (+' + best[1] + ')' : 'ослабьте фильтры или выберите другой источник',
  }
}

export function secondsLeft(rows, settings, analyses, elapsed = 0, duration = 0) {
  if (!rows.length) return 0
  let total = 0
  for (let i = 0; i < rows.length; i++) {
    const t = rows[i]
    const part = mediaWindow(t, settings, analyses)
    if (!i) {
      const end = duration && part.end === t.seconds ? duration : part.end
      total = Math.max(0, end - Math.max(elapsed, part.start)) / playRate(settings)
    } else {
      const overlap = transitionSeconds(settings, rows[i - 1], t, analyses)
      total += part.seconds - Math.min(total, overlap)
    }
  }
  return total
}

// A fixed duration is a hard limit. A clock goal permits the nearer whole-track finish on either side.
export function timedMix(input, minutes, rng = Math.random, options = {}) {
  const { settings = {}, analyses, previous, nearest = false, previousLeft = Infinity } = options
  const limit = minutes * 60
  const tracks = []
  const seen = new Set()
  let oneArtist = true
  if (!Number.isFinite(limit) || limit <= 0) return { rows: [], seconds: 0 }
  for (const t of input) {
    if (!t?.id || t.unavailable || seen.has(t.id) || !Number.isFinite(t.seconds) || t.seconds < 1) continue
    seen.add(t.id)
    const seconds = mediaWindow(t, settings, analyses).seconds
    if (seconds > 0 && (nearest || seconds <= limit + 8)) {
      if (tracks.length && tracks[0].t.artist !== t.artist) oneArtist = false
      tracks.push({ t, seconds })
    }
  }
  if (rng)
    for (let i = tracks.length - 1; i > 0; i--) {
      const j = Math.floor(rng() * (i + 1))
      ;[tracks[i], tracks[j]] = [tracks[j], tracks[i]]
    }
  let remaining = limit
  const rows = []
  while (tracks.length && remaining > 0.001 && rows.length < 300) {
    const left = rows.at(-1) || previous
    let best = -1,
      score = Infinity,
      used = 0
    const nearEnd = remaining < 330
    for (let i = 0; i < tracks.length; i++) {
      const { t, seconds } = tracks[i]
      const overlap = transitionSeconds(settings, left, t, analyses)
      const length = seconds - Math.min(overlap, rows.length ? Infinity : previousLeft)
      const gap = remaining - length
      if (length <= 0 || (gap < -0.0001 && (!nearest || (-gap >= remaining && (previous || rows.length)))))
        continue
      const same = !oneArtist && left?.artist && left.artist === t.artist
      const value = (nearEnd || gap < 0 ? Math.abs(gap) : 0) + (same ? (nearest ? 1 : limit) : 0)
      if (value < score) {
        best = i
        score = value
        used = length
      }
      if (!score) break
    }
    if (best < 0) break
    const { t } = tracks[best]
    tracks[best] = tracks.at(-1)
    tracks.pop()
    rows.push(t)
    remaining -= used
  }
  // A greedy choice can miss an exact finish, e.g. 210 + 120 when 180 + 120 is available.
  // Search a bounded set of alternative endings without reconsidering the entire library.
  if (nearest && Math.abs(remaining) > 0.5 && rows.length && tracks.length) {
    const prefix = rows.slice(0, -2)
    const last = rows.slice(-2)
    const start = prefix.at(-1) || previous
    const alternatives = [...last, ...tracks.slice(0, 126).map((x) => x.t)]
    const extra = (left, t, cap = Infinity) =>
      mediaWindow(t, settings, analyses).seconds -
      Math.min(cap, transitionSeconds(settings, left, t, analyses))
    const cap = prefix.length ? Infinity : previousLeft
    let best = remaining,
      tail = last
    const target = remaining + extra(start, last[0], cap) + (last[1] ? extra(last[0], last[1]) : 0)
    for (const a of alternatives) {
      const after = target - extra(start, a, cap)
      if (Math.abs(after) < Math.abs(best)) {
        best = after
        tail = [a]
      }
      if (after > 0)
        for (const b of alternatives) {
          if (b.id === a.id) continue
          const gap = after - extra(a, b)
          if (Math.abs(gap) < Math.abs(best)) {
            best = gap
            tail = [a, b]
          }
          if (Math.abs(best) < 0.01) break
        }
      if (Math.abs(best) < 0.01) break
    }
    return { rows: [...prefix, ...tail], seconds: limit - best }
  }
  return { rows, seconds: limit - remaining }
}

// Keep the played prefix (including intentional duplicates), and prefer the existing order on a tie.
export function replan(goal, queue, index, settings, analyses, elapsed, duration, now = Date.now()) {
  const current = queue[index]
  if (!goal?.end || !current) return queue
  const left = secondsLeft([current], settings, analyses, elapsed, duration)
  const target = (goal.end - now) / 1000 - left
  const prefix = queue.slice(0, index + 1)
  const used = new Set(prefix.map((t) => t.id))
  const candidates = [...queue.slice(index + 1), ...goal.pool].filter((t) => !used.has(t.id))
  const planned = timedMix(candidates, target / 60, null, {
    settings,
    analyses,
    previous: current,
    previousLeft: left,
    nearest: true,
  })
  const existing = secondsLeft(queue.slice(index), settings, analyses, elapsed, duration) - left
  return Math.abs(existing - target) <= Math.abs(planned.seconds - target) + 0.01
    ? queue
    : [...prefix, ...planned.rows]
}
