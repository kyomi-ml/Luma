import { fingerprint, normalize } from './library.mjs'
import { deadlineAt } from './mix.mjs'
import { mediaWindow, tempo, transitionSeconds } from './soundPlan.mjs'

// Tempo targets guide ranking only. They are never presented as measured audio.
export const scenes = {
  personal: { title: 'Для меня', hint: 'Личные отметки и разнообразие' },
  focus: { title: 'Работа', hint: 'Ровный темп', arc: [88, 98, 90] },
  road: { title: 'Дорога', hint: 'Плавный разгон', arc: [92, 111, 126] },
  train: { title: 'Тренировка', hint: 'Разминка, пик и заминка', arc: [100, 146, 98] },
  evening: { title: 'Вечер', hint: 'Постепенное замедление', arc: [104, 85, 68] },
}
export const initialSense = { scene: 'personal', minutes: 30, query: '', liked: false }
const clean = (s) => typeof s === 'string' ? s.replace(/\s+/g, ' ').trim() : ''
const number = (v, min, max) => Number.isInteger(v) && v >= min && v <= max

// Profile settings may originate in an older backup. Never hydrate arbitrary objects as rules.
export function sensePresets(settings) {
  const rows = settings?.sensePresets
  if (!Array.isArray(rows) || settings.privateMode) return []
  return rows.filter((s) =>
    s && typeof s.scene === 'string' && Object.hasOwn(scenes, s.scene) &&
    number(s.minutes, 1, 360) && typeof s.liked === 'boolean' &&
    typeof s.query === 'string' && s.query.length <= 180 &&
    clean(s.name) && s.name.length <= 48,
  ).slice(0, 40)
}

export function saveScenario(settings, name, input) {
  if (settings.privateMode) throw Error('В приватном режиме сценарии не сохраняются.')
  const title = clean(name)
  const saved = sensePresets(settings)
  if (saved.some((row) => row.name.toLowerCase() === title.toLowerCase()))
    throw Error('Сценарий с таким названием уже есть.')
  if (saved.length >= 40) throw Error('Сохранено 40 сценариев. Удалите ненужный.')
  const row = {
    name: title, query: clean(input.query), scene: input.scene, minutes: Number(input.minutes), liked: !!input.liked,
  }
  if (!sensePresets({ sensePresets: [row] }).length) throw Error('Проверьте название и длительность.')
  return [row, ...saved]
}

const moods = [
  ['train', /трениров\p{L}*|пробеж\p{L}*|бег\p{L}*|спорт\p{L}*|разминк\p{L}*|зал[ае]?/u],
  ['focus', /работ\p{L}*|уч[её]б\p{L}*|концентрац\p{L}*|фокус\p{L}*|кодинг\p{L}*/u],
  ['road', /дорог\p{L}*|поездк\p{L}*|машин\p{L}*|рул[её]м|вождени\p{L}*/u],
  ['evening', /вечер\p{L}*|сон|сна|сном|отдых\p{L}*|ноч\p{L}*/u],
]
// Match tags in both languages, without guessing genre or vocals from the waveform.
const tags = [
  ['джаз', /джаз\p{L}*|jazz/u],
  ['рок', /рок[ау]?|rock/u],
  ['рэп', /рэп[ау]?|реп[ау]?|rap|hip hop|хип хоп/u],
  ['поп', /попса|поп|pop/u],
  ['эмбиент', /эмбиент\p{L}*|ambient/u],
  ['электроника', /электрон\p{L}*|electron\p{L}*/u],
  ['классика', /классик\p{L}*|классическ\p{L}*|classical/u],
  ['лоу-фай', /лоу? ?фай|lo ?fi/u],
  ['инструментал', /инструментал\p{L}*|instrumental/u],
]
const words = (re) => new RegExp('(?:^|\\s)(' + re.source + ')(?=\\s|$)', 'u')
const styles = tags.map(([label, pattern]) => ({ label, match: words(pattern) }))

export function parseSense(input, settings = {}, now = Date.now()) {
  let text = clean(input.query).toLowerCase().replace(/ё/g, 'е')
  if (text.length > 180) throw Error('Сократите запрос до 180 символов.')
  const spec = {
    scene: Object.hasOwn(scenes, input.scene) ? input.scene : 'personal',
    minutes: Number(input.minutes), liked: !!input.liked, days: Number(settings.noRepeat) || 0,
    include: [], exclude: [], terms: [], min: 0, max: 0,
  }
  text = text.replace(/[«"]([^»"]+)[»"]/gu, (_, term) => {
    spec.terms.push(normalize(term))
    return ' '
  })
  text = text.replace(/(?:до|к)\s*(\d{1,2}:\d\d)/u, (_, time) => {
    spec.end = deadlineAt(time.padStart(5, '0'), now)
    if (!spec.end) throw Error('Проверьте время окончания.')
    return ' '
  })
  let duration = 0, explicit = false
  text = text.replace(/полтора\s+часа|полчаса|час(?=\s|$|,)|(\d+)\s*(час\p{L}*|ч|минут\p{L}*|мин|м)(?!\p{L})/gu,
    (phrase, amount, unit) => {
      explicit = true
      duration += amount ? Number(amount) * (unit[0] === 'ч' ? 60 : 1)
        : phrase === 'полчаса' ? 30 : phrase === 'час' ? 60 : 90
      return ' '
    })
  if (spec.end && explicit) throw Error('Укажите длительность или время окончания.')
  if (explicit) spec.minutes = duration
  if (spec.end) spec.minutes = (spec.end - now) / 60000
  if (spec.minutes < 1 || spec.minutes > 360 || (!spec.end && !Number.isInteger(spec.minutes)))
    throw Error('Выберите от 1 минуты до 6 часов.')
  text = text.replace(/(?:от\s*)?(\d+)\s*(?:-|–|—|до)\s*(\d+)\s*(?:bpm|ударов)/iu, (_, a, b) => {
    spec.min = Number(a)
    spec.max = Number(b)
    if (spec.min < 30 || spec.max > 300 || spec.min > spec.max) throw Error('Проверьте диапазон BPM.')
    return ' '
  }).replace(/(до|от|около)?\s*(\d+)\s*(?:bpm|ударов)/iu, (_, mode, n) => {
    const bpm = Number(n)
    if (!number(bpm, 30, 300)) throw Error('Укажите темп от 30 до 300 BPM.')
    spec.min = mode === 'до' ? 0 : bpm - (mode === 'около' ? 5 : 0)
    spec.max = mode === 'от' ? 0 : bpm + (mode === 'около' ? 5 : 0)
    return ' '
  })
  text = normalize(text)
  text = text.replace(/без (?:повторов|недавних)(?: за (сутки|день|неделю|месяц))?/u, (_, term) => {
    spec.days = Math.max(spec.days, term === 'месяц' ? 30 : term === 'неделю' ? 7 : 1)
    return ' '
  })
  if (settings.privateMode) spec.days = 0
  if (/без (слов|вокала)/u.test(text)) text = text.replace(/без (слов|вокала)/u, 'инструментал')
  if (/любим\p{L}*|понравивш\p{L}*/u.test(text)) {
    spec.liked = true
    text = text.replace(/любим\p{L}*|понравивш\p{L}*/gu, ' ')
  }
  for (const [scene, pattern] of moods) {
    if (!words(pattern).test(text)) continue
    spec.scene = scene
    text = text.replace(words(pattern), ' ')
    break
  }
  if (/спокойн\p{L}*|медленн\p{L}*|расслаб\p{L}*/u.test(text)) {
    if (spec.scene === 'personal') spec.scene = 'evening'
    text = text.replace(/спокойн\p{L}*|медленн\p{L}*|расслаб\p{L}*/gu, ' ')
  }
  if (/бодр\p{L}*|энергич\p{L}*|быстр\p{L}*/u.test(text)) {
    if (spec.scene === 'personal') spec.scene = 'train'
    text = text.replace(/бодр\p{L}*|энергич\p{L}*|быстр\p{L}*/gu, ' ')
  }
  for (const style of styles) {
    text = text.replace(style.match, (matched, token, position, source) => {
      const before = source.slice(0, position)
      const excluded = /(?:^|\s)без\s*$/u.test(before)
      spec[excluded ? 'exclude' : 'include'].push(style.label)
      return ' '
    })
  }
  const filler = new Set('на для из мои моих только мне в по и музыку музыка треки треков песен песни подбери собери включи хочу микс плейлист с под перед во время за жанр'.split(' '))
  if (spec.exclude.length) filler.add('без')
  spec.terms.push(...text.split(/\s+/).filter((term) => term && !filler.has(term)))
  return spec
}

function historyOf(journal, now) {
  const starts = new Map()
  for (const row of journal) {
    if (row.failed || !row.title || !Number.isFinite(row.at) || row.at > now) continue
    const key = fingerprint(row)
    const item = starts.get(key) || { n: 0, skips: 0, last: 0 }
    item.last = Math.max(row.at, item.last)
    item.n++
    if (row.skipped) item.skips++
    starts.set(key, item)
  }
  return starts
}

function bpmTarget(arc, progress) {
  if (!arc) return null
  const n = progress < 0.5 ? 0 : 1
  return arc[n] + (arc[n + 1] - arc[n]) * (progress * 2 - n)
}

function matchTags(t, spec, included, excluded) {
  if (!spec.terms.length && !included.length && !excluded.length) return true
  const tags = normalize([t.genre, t.genres, t.mood].join(' '))
  if (excluded.some((style) => style.match.test(tags))) return false
  if (included.length && !included.every((style) => style.match.test(tags))) return false
  const text = normalize([t.title, t.artist, t.album, t.albumArtist, tags].join(' '))
  return spec.terms.every((term) => text.includes(term))
}

function explain(row, spec) {
  const notes = []
  if (row.liked) notes.push('В любимых')
  if (row.stat) {
    notes.push('Запусков в журнале · ' + row.stat.n)
    if (row.stat.skips) notes.push('Пропусков · ' + row.stat.skips)
  }
  if (spec.include.length) notes.push('Теги · ' + spec.include.join(', '))
  if (row.bpm) notes.push(row.bpm + ' BPM · ' + (row.track.bpm ? 'тег' : 'оценка по аудио'))
  if (spec.terms.length) notes.push('Совпадение · ' + spec.terms.join(', '))
  if (!notes.length) notes.push('Из ваших файлов · подходит по длительности')
  return notes.join(' / ')
}

export async function planSense({
  input, files, likedIds = new Set(), journal = [], settings = {}, analyses = {},
  now = Date.now(), random = Math.random, signal,
}) {
  signal?.throwIfAborted()
  const spec = parseSense(input, settings, now)
  const arc = scenes[spec.scene].arc
  const limit = spec.minutes * 60
  const stats = historyOf(settings.privateMode ? [] : journal, now)
  const included = styles.filter((s) => spec.include.includes(s.label))
  const excluded = styles.filter((s) => spec.exclude.includes(s.label))
  const rejected = { unknownLength: 0, recent: 0, missingBpm: 0, tooLong: 0 }
  const pool = []
  const byRank = (a, b) => b.rank - a.rank
  let matches = 0
  for (let i = 0; i < files.length; i++) {
    if (i && i % 1024 === 0) {
      await new Promise((resume) => setTimeout(resume, 0))
      signal?.throwIfAborted()
    }
    const track = files[i]
    if (!track?.file || !track.id || track.unavailable || String(track.file).startsWith('cloud-')) continue
    const liked = likedIds.has(track.id)
    if (spec.liked && !liked) continue
    if (!matchTags(track, spec, included, excluded)) continue
    const seconds = mediaWindow(track, settings, analyses).seconds
    if (!seconds) { rejected.unknownLength++; continue }
    if (seconds > limit + 8) { rejected.tooLong++; continue }
    const bpm = tempo(track, analyses)
    if ((spec.min || spec.max) && !bpm) { rejected.missingBpm++; continue }
    if (spec.min && bpm < spec.min || spec.max && bpm > spec.max) continue
    const key = fingerprint(track)
    const stat = stats.get(key)
    if (spec.days && stat && now - stat.last < spec.days * 86400000) {
      rejected.recent++
      continue
    }
    // Starts need not be completed plays. Weight observed skips separately.
    const familiarity = stat
      ? Math.min(3, stat.n) - Math.min(9, stat.skips * 3) - (now - stat.last < 86400000 ? 4 : 0)
      : 0
    const fit = !arc || !bpm ? 0 : Math.max(0, 6 - Math.min(...arc.map((target) => Math.abs(bpm - target))) / 5)
    const rank = (liked ? 5 : 0) + familiarity + fit + random() * 5
    pool.push({ track, key, seconds, bpm, liked, stat, rank })
    matches++
    // Bound the detailed transition search without giving the first folder exclusive priority.
    if (pool.length >= 1536) pool.sort(byRank).splice(768)
  }
  pool.sort(byRank).splice(768)
  const rows = [], points = [], used = new Set(), ids = new Set()
  let total = 0
  while (pool.length && rows.length < 300 && total < limit) {
    if (rows.length && rows.length % 16 === 0) {
      await new Promise((resume) => setTimeout(resume, 0))
      signal?.throwIfAborted()
    }
    const prev = rows.at(-1)
    let best = -1, start = 0, max = -Infinity
    for (const [i, row] of pool.entries()) {
      if (ids.has(row.track.id) || used.has(row.key)) continue
      const overlap = Math.min(total, transitionSeconds(settings, prev, row.track, analyses))
      const length = row.seconds - overlap
      const left = limit - total - length
      if (length <= 0 || left < -0.00001) continue
      const target = bpmTarget(arc, (total + length / 2) / limit)
      const proximity = target && row.bpm ? 10 - Math.min(20, Math.abs(row.bpm - target) / 3) : 0
      const repeat = prev?.artist && prev.artist === row.track.artist ? 7 : 0
      const finish = limit - total < 330 ? Math.min(8, left / 18) : 0
      const score = row.rank + proximity - repeat - finish
      if (score > max) {
        max = score
        start = total - overlap
        best = i
      }
    }
    if (best < 0) break
    const [row] = pool.splice(best, 1)
    ids.add(row.track.id)
    used.add(row.key)
    rows.push(row.track)
    points.push({ at: start, bpm: row.bpm || null, reason: explain(row, spec) })
    total = start + row.seconds
  }
  return { rows, points, seconds: total, spec, rejected, matches }
}
