export const normalize = (s) =>
  String(s || '')
    .normalize('NFKC')
    .toLowerCase()
    .replace(/ё/g, 'е')
    .replace(/[^\p{L}\d]+/gu, ' ')
    .trim()
export const fingerprint = (t) => normalize(t.artist) + '|' + normalize(t.title)
export function duplicates(list) {
  const groups = new Map()
  for (const t of list) {
    const key = fingerprint(t)
    if (!groups.has(key)) groups.set(key, [])
    groups.get(key).push(t)
  }
  return [...groups.values()].filter((g) => g.length > 1)
}
export function fresh(rows, history, days, now = Date.now()) {
  if (!days) return rows
  const recent = new Set(history.filter((t) => !t.failed && t.at > now - days * 86400000).map(fingerprint))
  return rows.filter((t) => !recent.has(fingerprint(t)))
}
export function smart(rows, rule, quality = {}) {
  const keywords = normalize(rule.term).split(' ')
  return rows.filter(
    (t) =>
      keywords.every((k) => normalize([t.title, t.artist, t.album].join(' ')).includes(k)) &&
      (!rule.duration || t.seconds <= rule.duration * 60) &&
      (!rule.mode ||
        (rule.mode === 'local'
          ? t.file
          : rule.mode === 'explicit'
            ? t.explicit
            : rule.mode === 'clean'
              ? !t.explicit
              : /Lossless|Hi-Res/.test(t.format || quality[t.id]))),
  )
}
const styles = [
  [/джаз|jazz/, 'jazz'],
  [/хип хоп|рэп|реп|rap|hip hop/, 'hip hop'],
  [/рок|rock/, 'rock'],
  [/метал|metal/, 'metal'],
  [/фонк|phonk/, 'phonk'],
  [/техно|techno/, 'techno'],
  [/хаус|house/, 'house'],
  [/лоу фай|lo fi|lofi/, 'lofi'],
  [/поп|pop/, 'pop'],
  [/классич|фортепиано/, 'piano'],
  [/электрон/, 'electronic'],
  [/инди/, 'indie'],
]
const moods = [
  [/дожд|осен|rain/, 'rain'],
  [/ноч|дорог|машин|поезд|рулём/, 'night drive'],
  [/трен|зал|бег|спорт/, 'workout'],
  [/весел|вечерин|танц/, 'dance'],
  [/груст|меланх|печал/, 'sad'],
  [/сон|спать|сна/, 'sleep'],
  [/учеб|учёб|работ|концентраци/, 'focus'],
  [/споко|отдых|тих|расслаб/, 'chill'],
  [/бас/, 'bass'],
]
export function describe(text) {
  const q = normalize(text)
  const tags = [
    styles.find(([r]) => r.test(q))?.[1],
    ...moods.filter(([r]) => r.test(q)).map((x) => x[1]),
  ].filter(Boolean)
  if (!tags.length) return [text]
  const lang = /русск|на русском/.test(q) ? 'русский ' : ''
  return [...new Set([lang + tags.slice(0, 2).join(' '), lang + tags[0], ...tags.slice(1, 3)])].slice(0, 3)
}
export async function discover(call, text, history, days) {
  const lists = await Promise.allSettled(describe(text).map(async (q) => (await call('search', q, 0)).tracks))
  const sets = lists.filter((x) => x.status === 'fulfilled').map((x) => x.value)
  if (!sets.length) throw Error('Поиск недоступен. Проверьте подключение.')
  const rows = new Map()
  for (let n = 0; n < Math.max(0, ...sets.map((s) => s.length)); n++)
    for (const set of sets) {
      const t = set[n]
      if (t && !t.unavailable && !rows.has(fingerprint(t))) rows.set(fingerprint(t), t)
    }
  return fresh([...rows.values()], history, days)
}
export function summary(items, from = 0, to = Infinity) {
  const rows = items.filter((t) => !t.failed && t.at >= from && t.at < to)
  const top = (key) => {
    const counts = new Map()
    for (const t of rows) {
      const name = key(t)
      counts.set(name, 1 + (counts.get(name) || 0))
    }
    return [...counts].sort((a, b) => b[1] - a[1]).slice(0, 8)
  }
  return {
    total: rows.length,
    tracks: top((t) => t.title + ' · ' + t.artist),
    artists: top((t) => t.artist),
    hours: top((t) => new Date(t.at).getHours()),
    distinct: new Set(rows.map(fingerprint)).size,
    days: new Set(rows.map((t) => new Date(t.at).toDateString())).size,
  }
}
// A card, playlist or history entry may already be a row from the alternative
// index. Merely returning it would keep requesting that audio in catalogue mode.
export function catalogVersion(t) {
  if (!t.audio && !t.changed) return t
  const { audio, changed, ...row } = t
  return row
}
export function selectVersion(t, choice, base, patch, merge) {
  if (choice === 'catalog') return catalogVersion(t)
  // Never apply remote metadata to a local recording. A user-supplied
  // replacement can change its source, but never its queue identity.
  if (t.file) base = undefined
  const extra = choice === 'original' ? base : choice === 'custom' ? patch : patch ? merge(base, patch) : base
  if (!extra || !Object.keys(extra).length) return t.file && t.audio ? catalogVersion(t) : t
  const version = merge(t, extra)
  version.id = t.id
  if (version.file) delete version.audio
  version.changed = true
  return version
}
