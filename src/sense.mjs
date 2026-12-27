import { fingerprint, normalize } from './library.mjs'
import { deadlineAt, secondsLeft } from './mix.mjs'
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
const deviceId = (id) => typeof id === 'string' && /^local-[a-zA-Z0-9_-]{1,128}$/.test(id)
const local = (track) => deviceId(track?.id) && typeof track.file === 'string' && track.file &&
  !track.unavailable && !track.file.startsWith('cloud-')

// Keep only the ordered IDs of a started mix. Queries, file paths, titles and
// personal tags are never copied into the widget or the exported preferences.
export function rememberSense(settings, rows) {
  if (settings.privateMode || !Array.isArray(rows) || !rows.length || rows.length > 300 || !rows.every(local))
    return null
  return rows.map(({ id }) => id)
}

export function restoreSense(settings, indexed, analyses) {
  const ids = settings.senseLast
  if (settings.privateMode || !Array.isArray(ids) || !ids.length || ids.length > 300 || !ids.every(deviceId))
    return null
  const rows = ids.map((id) => indexed.get(id)).filter(local)
  return { rows, missing: ids.length - rows.length, seconds: secondsLeft(rows, settings, analyses) }
}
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
  ['train', /трениров\p{L}*|пробеж\p{L}*|бег\p{L}*|спорт\p{L}*|разминк\p{L}*|зал[ае]?|work ?out|training|running|run|sports?|gym|warm up|exercise/u],
  ['focus', /работ\p{L}*|уч[её]б\p{L}*|концентрац\p{L}*|фокус\p{L}*|кодинг\p{L}*|work(?:ing)?|stud(?:y|ying)|concentrat(?:ion|e)|focused work|focus(?:ing|ed)?|coding/u],
  ['road', /дорог\p{L}*|поездк\p{L}*|машин\p{L}*|рул[её]м|вождени\p{L}*|road(?: trip)?|trip|car|driv(?:e|ing)|commut(?:e|ing)/u],
  ['evening', /вечер\p{L}*|сон|сна|сном|отдых\p{L}*|ноч\p{L}*|evening|sleep(?:ing)?|rest(?:ing)?|night|bedtime/u],
]
// Match tags in both languages, without guessing genre or vocals from the waveform.
const tags = [
  ['джаз', /джаз\p{L}*|jazz/u],
  ['рок', /рок[ау]?|rock/u],
  ['рэп', /рэп[ау]?|реп[ау]?|rap|hip ?hop|хип хоп/u],
  ['поп', /попса|поп|pop/u],
  ['эмбиент', /эмбиент\p{L}*|ambient/u],
  ['электроника', /электрон\p{L}*|electron\p{L}*/u],
  ['классика', /классик\p{L}*|классическ\p{L}*|classical/u],
  ['лоу-фай', /лоу? ?фай|lo ?fi/u],
  ['инструментал', /инструментал\p{L}*|instrumentals?/u],
]
const words = (re) => new RegExp('(?:^|\\s)(' + re.source + ')(?=\\s|$)', 'u')
const styles = tags.map(([label, pattern]) => ({ label, match: words(pattern) }))

// Keep query language independent from the display language. Persist the original query only.
const filler = new Set((
  'на для из мои моих только мне в по и музыку музыка треки треков песен песни подбери собери включи хочу микс плейлист с под перед во время за жанр ' +
  'a an the me for of to i want my only in on during and music tracks songs play make mix playlist with genre at by please'
).split(' '))

const durationWords = {
  one: 1, two: 2, three: 3, four: 4, five: 5, six: 6, seven: 7, eight: 8, nine: 9, ten: 10,
  eleven: 11, twelve: 12, thirteen: 13, fourteen: 14, fifteen: 15, sixteen: 16,
  seventeen: 17, eighteen: 18, nineteen: 19, twenty: 20, thirty: 30, forty: 40,
  fifty: 50, sixty: 60, seventy: 70, eighty: 80, ninety: 90,
}

const repeatRule = new RegExp(
  '(?:^|\\s)(?:без (?:повторов|недавних)|(?:no|without) (?:repeats?|repeating (?:tracks|songs)|recent(?: tracks| songs| plays)?))' +
  '(?:(?: (?:за|for|in|from|within|over))?(?: the)?(?: last| past| previous)?' +
  '(?: (\\d+|a|' + Object.keys(durationWords).join('|') + '))? ' +
  '(сутки|день|дня|дней|неделю|месяц|days?|weeks?|months?))?(?=\\s|$)', 'gu',
)

function timing(text, spec, now) {
  function deadline(hour, minutes, suffix) {
    if (spec.end || (suffix && !number(+hour, 1, 12))) throw Error('Проверьте время окончания.')
    const h = suffix ? (+hour % 12) + (suffix === 'pm' ? 12 : 0) : +hour
    spec.end = deadlineAt(String(h).padStart(2, '0') + ':' + minutes, now)
    if (!spec.end) throw Error('Проверьте время окончания.')
    return ' '
  }
  text = text
    .replace(/(?<!\p{L})(?:до|к|until|till|by|end at|finish at)\s*(\d{1,2}):(\d\d)(?:\s*(am|pm))?(?![\p{L}\d])/gu,
      (_, h, m, suffix) => deadline(h, m, suffix))
    .replace(/\b(?:until|till|by|end at|finish at)\s+(\d{1,2})\s*(am|pm)\b/gu,
      (_, h, suffix) => deadline(h, '00', suffix))
  if (/\d\s*:\s*\d/.test(text)) throw Error('Проверьте время окончания.')
  text = text
    .replace(/\b(twenty|thirty|forty|fifty|sixty|seventy|eighty|ninety)[ -](one|two|three|four|five|six|seven|eight|nine)(?= (?:minutes?|mins?)\b)/gu,
      (_, tens, units) => String(durationWords[tens] + durationWords[units]))
    .replace(/\b([a-z]+)(?=(?: and a half)? (?:hours?|hrs?|minutes?|mins?)\b)/gu,
      (word) => Object.hasOwn(durationWords, word) ? String(durationWords[word]) : word)
    .replace(/\b(\d+) (?:and a half hours?|hours? and a half)\b/gu, '$1 hours 30 minutes')
  let duration = 0, explicit = false
  text = text.replace(/(?<![\p{L}\d])(?:полтора часа|полчаса|(?<!\d )час|an? hour and a half|half (?:an? )?hour|an? hour)(?!\p{L})/gu,
    (phrase) => {
      explicit = true
      duration += phrase === 'полтора часа' || phrase.endsWith('and a half') ? 90
        : phrase === 'полчаса' || phrase.startsWith('half ') ? 30 : 60
      return ' '
    })
  text = text.replace(/(?<!\d)(-?\d+(?:[.,]\d+)?)[ -]*(час\p{L}*|ч|минут\p{L}*|мин|м|hours?|hrs?|h|minutes?|mins?|m)(?!\p{L})/gu,
    (_, amount, unit) => {
      const n = Number(amount.replace(',', '.')) * (/^[чh]/.test(unit) ? 60 : 1)
      if (!number(n, 0, 360)) throw Error('Выберите от 1 минуты до 6 часов.')
      explicit = true
      duration += n
      return ' '
    })
  if (spec.end && explicit) throw Error('Укажите длительность или время окончания.')
  if (explicit) spec.minutes = duration
  if (spec.end) spec.minutes = (spec.end - now) / 60000
  if (spec.minutes < 1 || spec.minutes > 360 || (!spec.end && !Number.isInteger(spec.minutes)))
    throw Error('Выберите от 1 минуты до 6 часов.')
  return text
}

function tempoRange(text, spec) {
  text = text.replace(/(?<![\p{L}\d])(?:(?:от|from|between)\s*)?(\d+)\s*(?:-|–|—|до|to|and)\s*(\d+)\s*(?:bpm|ударов)(?!\p{L})/u, (_, a, b) => {
    spec.min = Number(a)
    spec.max = Number(b)
    if (spec.min < 30 || spec.max > 300 || spec.min > spec.max) throw Error('Проверьте диапазон BPM.')
    return ' '
  }).replace(/(?<![\p{L}\d])(до|от|около|up to|at most|at least|from|around|about|under|below|above|over)?\s*(\d+)\s*(?:bpm|ударов)(?!\p{L})/u, (_, mode, n) => {
    const bpm = Number(n)
    if (spec.min || !number(bpm, 30, 300)) throw Error('Укажите темп от 30 до 300 BPM.')
    const near = ['около', 'around', 'about'].includes(mode)
    const below = mode === 'under' || mode === 'below'
    const above = mode === 'above' || mode === 'over'
    if ((below && bpm === 30) || (above && bpm === 300)) throw Error('Проверьте диапазон BPM.')
    spec.min = below || ['до', 'up to', 'at most'].includes(mode) ? 0
      : above ? bpm + 1 : near ? Math.max(30, bpm - 5) : bpm
    spec.max = above || ['от', 'at least', 'from'].includes(mode) ? 0
      : below ? bpm - 1 : near ? Math.min(300, bpm + 5) : bpm
    return ' '
  })
  if (words(/bpm|ударов/).test(text)) throw Error('Проверьте диапазон BPM.')
  return text
}

function genresIn(text, spec) {
  // Parse left to right so "no pop or rap" excludes both, regardless of tag order.
  const genre = new RegExp('(?:^|\\s)(?:(без|no|without|excluding|except|or|and|и|или)\\s+)?(' +
    tags.map(([, pattern]) => pattern.source).join('|') + ')(?=\\s|$)', 'gu')
  let previousExclusion = -1
  return text.replace(genre, (phrase, prefix, token, offset) => {
    const style = styles.find((s) => s.match.test(token))
    const negative = ['без', 'no', 'without', 'excluding', 'except'].includes(prefix) ||
      (previousExclusion === offset && ['and', 'or', 'и', 'или'].includes(prefix))
    previousExclusion = negative ? offset + phrase.length : -1
    const list = negative ? spec.exclude : spec.include
    if ((negative ? spec.include : spec.exclude).includes(style.label))
      throw Error('Один и тот же жанр включён и исключён. Уточните запрос.')
    if (!list.includes(style.label)) list.push(style.label)
    return ' '
  })
}

export function parseSense(input, settings = {}, now = Date.now()) {
  let text = clean(input.query).toLowerCase().replace(/ё/g, 'е')
  if (text.length > 180) throw Error('Сократите запрос до 180 символов.')
  const spec = {
    scene: Object.hasOwn(scenes, input.scene) ? input.scene : 'personal',
    minutes: Number(input.minutes), liked: !!input.liked, days: Number(settings.noRepeat) || 0,
    include: [], exclude: [], terms: [], min: 0, max: 0,
  }
  text = text.replace(/[«“"]([^»”"]+)[»”"]/gu, (_, term) => {
    spec.terms.push(normalize(term))
    return ' '
  })
  text = normalize(tempoRange(timing(text, spec, now), spec))
  text = text.replace(repeatRule, (_, amount, term = '') => {
    const count = amount === 'a' || !amount ? 1 : durationWords[amount] ?? Number(amount)
    const days = count *
      (/^(месяц|month)/.test(term) ? 30 : /^(неделю|week)/.test(term) ? 7 : 1)
    if (!number(days, 1, 365)) throw Error('Выберите срок без повторов от 1 до 365 дней.')
    spec.days = Math.max(spec.days, days)
    return ' '
  })
  if (settings.privateMode) spec.days = 0
  text = text.replace(/(?:^|\s)(?:без (?:слов|вокала)|(?:no|without) (?:vocals?|lyrics|words)(?: (?:or|and) (?:vocals?|lyrics|words))?)(?=\s|$)/gu, ' инструментал')
  text = text.replace(/(?:^|\s)(?:любим\p{L}*|понравивш\p{L}*|liked|favou?rites?)(?=\s|$)/gu, () => {
    spec.liked = true
    return ' '
  })
  text = text.replace(/(?:^|\s)(?:для меня|for me|personal)(?=\s|$)/u, () => {
    spec.scene = 'personal'
    return ' '
  })
  for (const [scene, pattern] of moods) {
    if (!words(pattern).test(text)) continue
    spec.scene = scene
    text = text.replace(words(pattern), ' ')
    break
  }
  text = text.replace(/(?:^|\s)(?:спокойн\p{L}*|медленн\p{L}*|расслаб\p{L}*|calm|slow|relax(?:ing)?|chill|quiet)(?=\s|$)/gu, () => {
    if (spec.scene === 'personal') spec.scene = 'evening'
    return ' '
  })
  text = text.replace(/(?:^|\s)(?:бодр\p{L}*|энергич\p{L}*|быстр\p{L}*|energetic|upbeat|fast)(?=\s|$)/gu, () => {
    if (spec.scene === 'personal') spec.scene = 'train'
    return ' '
  })
  text = genresIn(normalize(text), spec)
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
