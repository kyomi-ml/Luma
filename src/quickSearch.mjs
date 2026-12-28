import { otherLayout } from './librarySearch.mjs'

import { sensitiveText } from './queryPrivacy.mjs'
export { sensitiveText }

// A single history, preserving the privacy of old device-only entries when reopened.
export function recentQueries(list, limit = 20) {
  if (!Array.isArray(list)) return []
  const recent = new Map()
  for (const entry of list) {
    if (!['На устройстве', 'Яндекс', 'Все'].includes(entry?.source)) continue
    const text = entry.text
    if (sensitiveText(text) || !text.trim() || text.length > 160 || text.trimStart().startsWith('>')) continue
    const key = text.trim().toLowerCase()
    if (!recent.has(key)) recent.set(key, entry)
    if (recent.size === limit) break
  }
  return [...recent.values()]
}

export function updateHistory(list, value, remove = false) {
  const text = value.trim()
  if (sensitiveText(value) || !text || text.length > 160 || text.startsWith('>')) return list
  const keep = recentQueries(list, 30).filter((entry) => entry.text.trim().toLowerCase() !== text.toLowerCase())
  if (!remove) keep.unshift({ source: 'Все', text })
  return keep.slice(0, 30)
}

// Keep the order within each ranking and make both visible even for a very large library.
// Prefer live matches to stored metadata. Titles alone do not identify a recording.
export function mergeSearch(local, catalog, extras = []) {
  const merged = new Map()
  function add(row) {
    if (row && !merged.has(row.id)) merged.set(row.id, row)
  }
  for (let i = 0; i < Math.max(local.length, catalog.length); i++) {
    add(local[i])
    add(catalog[i])
  }
  for (const row of extras) add(row)
  return [...merged.values()]
}

export function parseMusicLink(input) {
  if (typeof input !== 'string' || input.length > 2048) return
  const found =
    /^https:\/\/music\.yandex\.(?:ru|com|by|kz)\/(?:(?:album\/[1-9]\d{0,17}\/)?(track)|(artist|album))\/([1-9]\d{0,17})\/?(?:[?#][^\s\\]*)?$/i.exec(
      input.trim(),
    )
  if (found) return { kind: (found[1] || found[2]).toLowerCase(), id: found[3] }
}

const letter = Object.fromEntries(
  [...'абвгдежзийклмнопрстуфхцчшщъыьэюя'].map((c, i) => [
    c,
    [
      'a',
      'b',
      'v',
      'g',
      'd',
      'e',
      'zh',
      'z',
      'i',
      'y',
      'k',
      'l',
      'm',
      'n',
      'o',
      'p',
      'r',
      's',
      't',
      'u',
      'f',
      'kh',
      'ts',
      'ch',
      'sh',
      'shch',
      '',
      'y',
      '',
      'e',
      'yu',
      'ya',
    ][i],
  ]),
)
const normalize = (s) =>
  String(s ?? '')
    .normalize('NFKC')
    .toLowerCase()
    .replaceAll('ё', 'е')
    .replace(/[^\p{L}\p{N}]+/gu, ' ')
    .trim()
export const romanizeLetters = (s) => s.replace(/[а-я]/g, (c) => letter[c] ?? c)
export const romanize = (s) => romanizeLetters(normalize(s))
function fold(s) {
  const clean = normalize(s)
  return [clean, /[а-я]/.test(clean) ? romanize(clean) : clean]
}
export function searchTerms(input) {
  const [clean, latin] = fold(input.trim().slice(0, 160))
  const layout = normalize(otherLayout(input.trim()))
  const variants = [clean, latin, layout].map((s, i) => ({
    field: i === 1 ? 1 : 0,
    cost: i * 120,
    s,
    parts: s ? s.split(' ').slice(0, 16) : [],
  }))
  return variants.filter((x) => x.s && (x.field === 1 || (x.s === clean && x.cost === 0) || x.s !== clean))
}

export function oneTypo(a, b) {
  if (a.length < 4 || a.length > 48 || b.length < 3 || Math.abs(a.length - b.length) > 1 || a === b)
    return false
  let i = 0
  while (a[i] === b[i] && i < a.length) i++
  if (a.length !== b.length)
    return a.length > b.length ? a.slice(i + 1) === b.slice(i) : a.slice(i) === b.slice(i + 1)
  return (
    a.slice(i + 1) === b.slice(i + 1) ||
    (a[i] === b[i + 1] && a[i + 1] === b[i] && a.slice(i + 2) === b.slice(i + 2))
  )
}

export function makeEntry(title, artist, album) {
  const t = fold(title),
    a = fold(artist),
    r = fold(album)
  return [0, 1].map((i) => [t[i], a[i], r[i], (t[i] + ' ' + a[i] + ' ' + r[i]).trim()])
}

// First try exact phrases. Fuzzy work is limited to one missing long term in
// a shortlisted row. Equal scores keep their original playlist/library order.
function score([title, artist, album, all], { s, parts }, fuzzy) {
  if (title === s) return 0
  if (artist === s) return 4
  if (album === s) return 7
  if (title.startsWith(s)) return 10
  if (artist.startsWith(s)) return 12
  const pos = all.indexOf(s)
  if (pos >= 0) return 14 + Math.min(pos, 24)
  let a = Infinity,
    b = 0,
    missing = ''
  for (const word of parts) {
    const at = all.indexOf(word)
    if (at === -1) {
      if (missing || !fuzzy || word.length < 4 || word.length > 48 || /^[0-9]+$/.test(word)) return Infinity
      missing = word
    } else {
      a = Math.min(a, at)
      b = Math.max(b, at)
    }
  }
  if (!missing) return 42 + Math.min(42, b - a)
  // Swapping the two middle letters of a four-letter word breaks both
  // boundary pairs, e.g. «книо» for «кино». Still require the exact edit below.
  if (
    !all.includes(missing.slice(0, 2)) &&
    !all.includes(missing.slice(-2)) &&
    (missing.length !== 4 || !all.includes(missing[0] + missing[2]))
  ) return Infinity
  return all.split(' ').some((w) => oneTypo(missing, w)) ? 400 : Infinity
}
export function rankEntry(row, terms, ceiling = Infinity) {
  let best = Infinity
  for (const term of terms) {
    if (term.cost >= Math.min(ceiling, best)) continue
    const fields = row[term.field]
    if (term.field && fields[3] === row[0][3] && term.s === terms[0]?.s) continue
    const value = score(fields, term, Math.min(ceiling, best) > term.cost + 400 && term.cost < 240)
    best = Math.min(best, term.cost + value)
  }
  return best
}

export function collectTop(rows, terms, count = 8, start = 0, end = rows.length, hits = []) {
  if (!terms.length) return hits
  for (let i = start; i < end; i++) {
    const cutoff = hits.length === count ? hits[hits.length - 1].score : Infinity
    if (!cutoff) break
    const score = rankEntry(rows[i], terms, cutoff)
    if (score >= cutoff) continue
    let at = hits.length
    while (at && hits[at - 1].score > score) at--
    hits.splice(at, 0, { i, score })
    if (hits.length > count) hits.pop()
  }
  return hits
}
export function findTop(rows, text, count) {
  return collectTop(
    rows.map((fields) => makeEntry(...fields)),
    searchTerms(text),
    count,
  )
}

// A single pending suggestion per active profile. Enter can consume its
// result once, so finishing a query does not immediately repeat the request.
export function createSearchPreview(read, now = Date.now) {
  let pending = null
  async function suggest(text, signal) {
    signal.throwIfAborted()
    if (pending && !pending.complete && pending.text !== text) {
      try {
        await pending.promise
      } catch {}
      signal.throwIfAborted()
    }
    if (pending?.text === text && now() < pending.expires) return pending.promise
    const entry = { text, complete: false, expires: Infinity }
    entry.promise = read(text, 0).then(
      (result) => {
        entry.complete = true
        entry.expires = now() + 3000
        return result
      },
      (error) => {
        if (pending === entry) pending = null
        throw error
      },
    )
    pending = entry
    return entry.promise
  }
  function submit(text, page = 0) {
    const current = pending
    pending = null
    if (!page && current?.text === text && now() < current.expires) return current.promise
    return read(text, page)
  }
  return { suggest, submit }
}
