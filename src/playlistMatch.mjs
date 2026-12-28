import { normalize } from './library.mjs'

const unknownArtist =
  /^(?:локальный файл|неизвестный (?:исполнитель|артист)|разные (?:исполнители|артисты)|без исполнителя|неизвестен|unknown(?: artist)?|various artists)$/u
const unknownTitle = /^(?:без названия|unknown title|untitled)$/u
const clean = (s) => (typeof s === 'string' && s.length <= 512 ? s.trim() : '')
const key = (s) =>
  normalize(s.replace(/['’]/g, '')).replace(/[à-žḀ-ỿ]/gu, (c) => c.normalize('NFD').replace(/\p{M}/gu, ''))
const credit = (s) => key(s.replace(/\b(?:feat(?:uring)?|ft)\.?\s+/gi, ' '))

// Only these two explicitly validated fields can become an online search.
// In particular, never fall back to the file name, reference or an album URL.
function unsafe(s) {
  return (
    /[^\p{L}\p{M}\p{N} \p{Pd}.,!?+$&'’“”«»()[\]]/u.test(s) ||
    /[\p{L}\d]\.(?:[\p{L}]{2,}|mp[34]|m4a|[0-9])/iu.test(s) ||
    /(?:^|\s)(?:cookie|bearer|oauth|authorization|(?:access|refresh|id)?[ -]?token|password|signature|secret|пароль|api[ -]?key|session[ -]?id)\s+/i.test(
      s,
    ) ||
    /^(?:\d+|id[ -]?\d+|(?:local|personal|cloud|youtube|spotify|yt)-[a-z\d-]+)$/i.test(s) ||
    /\b(?:\d{6,}|[a-z\d-]{20,})\b/i.test(s) ||
    /\b(?=[a-z\d-]*\d)[a-z\d-]{11,}\b/i.test(s) ||
    /\b(?=[a-zA-Z]{11}\b)[a-zA-Z]*[a-z][A-Z]/.test(s)
  )
}

export function importQuery(row) {
  const raw = clean(row?.title).normalize('NFKC')
  if (
    /(?:^|\s)(?:[a-z]|file|https?|ftp|data|blob|spotify|youtube|apple|yandex|track|id):|(?:^|\s)[a-z][a-z\d+.-]*:\S/i.test(raw)
  )
    return ''
  const title = raw.replace(/: +/g, ' ')
  const artist = clean(row?.artist).normalize('NFKC')
  if (!title || !/\p{L}/u.test(title) || unknownTitle.test(key(title)) || unsafe(title) || unsafe(artist))
    return ''
  if (row.artist != null && (typeof row.artist !== 'string' || row.artist.length > 512)) return ''
  const ref = clean(row?.reference)
  if (ref && (title === ref || artist === ref || ref.endsWith(':' + title))) return ''
  const query = (unknownArtist.test(key(artist)) ? title : artist + ' ' + title).trim().replace(/ +/g, ' ')
  return query.length <= 250 && !unsafe(query) ? query : ''
}

// A label can move between a provider flag, its version field and a suffix
// in a pasted title. Keep named remixes, venues and dates in the title.
function markEdition(edition, name) {
  let field, flag
  if (/^(?:explicit|uncensored|без цензуры)(?: version)?$/u.test(name)) {
    field = 'explicit'
    flag = true
  } else if (/^(?:clean|censored|с цензурой)(?: version)?$/u.test(name)) {
    field = 'explicit'
    flag = false
  } else if (/^(?:live(?: version| recording)?|концерт(?:ная (?:версия|запись))?)$/u.test(name)) {
    field = 'live'
    flag = true
  } else if (/^(?:studio(?: version| recording)?|студийная (?:версия|запись))$/u.test(name)) {
    field = 'live'
    flag = false
  } else return false
  // A contradictory label and flag cannot establish a reliable match.
  if (edition[field] !== undefined && edition[field] !== flag) edition.conflict = true
  else edition[field] = flag
  return true
}

// A single searchable key suffices in the library index. Empty means no
// labels, while conflicting evidence (null) can never match automatically.
function editionKey({ explicit, live, conflict }) {
  if (conflict) return null
  const rating = explicit === undefined ? '' : explicit ? ' explicit' : ' clean'
  const recording = live === undefined ? '' : live ? ' live' : ' studio'
  return rating + recording
}

function metadata(value, seconds) {
  let title = clean(value?.title)
  let artist = credit(clean(value?.artist))
  if (unknownArtist.test(artist)) artist = ''
  const edition = {
    explicit: typeof value?.explicit === 'boolean' ? value.explicit : undefined,
    live: typeof value?.live === 'boolean' ? value.live : undefined,
    conflict: value?.editionConflict === true,
  }
  // Delimiters matter: an ordinary title like "Stay Clean" is not a label.
  for (;;) {
    const suffix = /(?:\(([^()]{1,32})\)|\[([^\[\]]{1,32})\]| [-–—] ([^()[\]]{1,32}))$/u.exec(title)
    if (!suffix?.index || !markEdition(edition, key(suffix[1] || suffix[2] || suffix[3]))) break
    title = title.slice(0, suffix.index).trimEnd()
  }
  // Credits move between title and artist fields in different export formats.
  const feat = title.match(/\s+[(\[]?(?:feat(?:uring)?|ft)\.?\s+([^)\]]+)[)\]]?$/iu)
  if (feat && artist) {
    const guest = credit(feat[1])
    if (guest && !artist.endsWith(' ' + guest)) artist += ' ' + guest
    title = title.slice(0, feat.index)
  }
  title = key(title)
  if (!title || unknownTitle.test(title)) return null
  const version = key(clean(value?.version))
  if (version && !markEdition(edition, version) && !title.endsWith(' ' + version)) title += ' ' + version
  return {
    track: value,
    title,
    artist,
    album: key(clean(value?.album)),
    seconds: Number.isFinite(seconds) && seconds > 0 ? seconds : 0,
    edition: editionKey(edition),
  }
}

function recording(track, seen) {
  if (!track || track.unavailable) return null
  const id = Number.isSafeInteger(track.id) && track.id > 0 ? String(track.id) : clean(track.id)
  if (!id || seen.has(id)) return null
  const fields = metadata(track, track.seconds)
  if (!fields) return null
  seen.add(id)
  return fields
}

const empty = () => ({ track: null, candidates: [] })
const candidateLimit = 8
const poolLimit = 48
const searchLimit = 30

// Loose title matches can only be offered for review. A shared artist or
// similar duration alone is not evidence that these are the same recording.
function similar(a, b) {
  if (a.startsWith(b + ' ') || b.startsWith(a + ' ')) return true
  const words = a.split(' ')
  if (words.length > 1 && words.filter((w) => w.length > 1 && b.includes(w)).length > words.length / 2)
    return true
  if (Math.min(a.length, b.length) < 4 || Math.abs(a.length - b.length) > 1 || /\d/.test(a + b)) return false
  let i = 0
  while (i < a.length && a[i] === b[i]) i++
  if (a[i] === b[i + 1] && a[i + 1] === b[i] && a.slice(i + 2) === b.slice(i + 2)) return true
  return a.slice(i + (a.length >= b.length ? 1 : 0)) === b.slice(i + (b.length >= a.length ? 1 : 0))
}

function rank(wanted, entries) {
  const ranked = []
  for (const entry of entries) {
    const title = entry.title === wanted.title
    const artist = !!wanted.artist && entry.artist === wanted.artist
    if (!title && !similar(wanted.title, entry.title)) continue
    const album = !!wanted.album && entry.album === wanted.album
    const both = wanted.seconds && entry.seconds
    const close = both && Math.abs(entry.seconds - wanted.seconds) <= 3
    const edition = entry.edition !== null && entry.edition === wanted.edition
    const exact = title && artist && edition && (!both || close) && (!entry.album || !wanted.album || album)
    const score = (title ? 50 : 0) + (artist ? 30 : 0) + (album ? 10 : 0) + (close ? 5 : both ? -20 : 0)
    ranked.push({ track: entry.track, exact, album, score })
  }
  ranked.sort((a, b) => Number(b.exact) - Number(a.exact) || b.score - a.score)
  const exact = ranked.filter((r) => r.exact)
  const releases = exact.filter((r) => r.album)
  const best = releases.length ? releases : exact
  return {
    track: best.length === 1 ? best[0].track : null,
    candidates: ranked.slice(0, candidateLimit).map((r) => r.track),
  }
}

export function matchCandidates(row, tracks) {
  const wanted = metadata(row, row?.duration)
  if (!wanted) return empty()
  const seen = new Set()
  return rank(wanted, tracks.map((track) => recording(track, seen)).filter(Boolean))
}

async function visit(rows, apply, { signal, onProgress }) {
  const total = rows.length
  const report = (done) => {
    signal?.throwIfAborted()
    onProgress?.(done, total)
    signal?.throwIfAborted()
  }
  report(0)
  let until = performance.now() + 5
  for (let i = 0; i < total; i++) {
    if (i && i % 64 === 0 && (i % 2048 === 0 || performance.now() >= until)) {
      report(i)
      await (globalThis.scheduler?.yield?.() ?? new Promise((resume) => setTimeout(resume, 0)))
      signal?.throwIfAborted()
      until = performance.now() + 5
    }
    apply(rows[i])
  }
  if (total) report(total)
}

// Most keys occur once. Only allocate a list for collisions. Fuzzy lookup
// ignores common words, so it only needs to know that a bucket overflowed.
function add(map, name, entry, limit = poolLimit) {
  const list = map.get(name)
  if (!list) map.set(name, entry)
  else if (Array.isArray(list)) {
    if (list.length <= limit && list.at(-1) !== entry) list.push(entry)
  } else if (list !== entry) map.set(name, [list, entry])
}

const items = (value) => (Array.isArray(value) ? value : [value])
const pair = (row) => row.artist + '|' + row.title

export async function createPlaylistIndex(tracks, options = {}) {
  const identities = new Map(),
    titles = new Map(),
    words = new Map(),
    prefixes = new Map()
  const seen = new Set(),
    all = []
  await visit(
    tracks,
    (track) => {
      const entry = recording(track, seen)
      if (!entry) return
      all.push(entry)
      const group = titles.get(entry.title)
      // If a title is extremely common (e.g. "Intro"), keep an independent
      // index by artist so even the last track in the library can be matched.
      if (group?.length === poolLimit) for (const prior of group) add(identities, pair(prior), prior)
      if (group?.length >= poolLimit) add(identities, pair(entry), entry)
      add(titles, entry.title, entry)
      for (const word of (entry.title + (entry.edition || '') + ' ' + entry.artist + ' ' + entry.album).split(' ')) {
        if (!word) continue
        add(words, word, entry)
        if (word.length >= 2) add(prefixes, word.slice(0, 2), entry, Infinity)
      }
    },
    options,
  )
  seen.clear()

  function match(row) {
    const wanted = metadata(row, row?.duration)
    if (!wanted) return empty()
    const group = titles.get(wanted.title)
    const direct =
      group?.length > poolLimit && wanted.artist ? (identities.get(pair(wanted)) ?? group) : group
    if (direct) {
      // A large collision cannot be settled safely from a truncated sample.
      if (direct.length > poolLimit)
        return { track: null, candidates: direct.slice(0, candidateLimit).map((e) => e.track) }
      return rank(wanted, items(direct))
    }
    // Broad terms like "track" must never trigger a library scan per input row.
    let pool
    for (const word of (wanted.title + ' ' + wanted.artist).split(' ')) {
      const bucket = words.get(word)
      if (!bucket) continue
      const list = items(bucket)
      if (list.length <= poolLimit && (!pool || list.length < pool.length)) pool = list
    }
    if (!pool && wanted.title.length >= 4) {
      const prefix = prefixes.get(wanted.title.slice(0, 2))
      if (prefix && (!Array.isArray(prefix) || prefix.length <= poolLimit)) pool = items(prefix)
    }
    return pool ? rank(wanted, pool) : empty()
  }

  function search(query) {
    const text = key(clean(query))
    if (!text) return []
    const parts = text.split(' ')
    let pool = all
    for (const part of parts) {
      if (part.length < 2) continue
      const bucket = prefixes.get(part.slice(0, 2))
      if (!bucket) return []
      const list = items(bucket)
      if (list.length < pool.length) pool = list
    }
    const same = titles.get(text)
    const matches = same
      ? items(same)
          .slice(0, searchLimit)
          .map((e) => e.track)
      : []
    if (matches.length === searchLimit) return matches
    for (const entry of pool) {
      if (
        entry.title !== text &&
        parts.every(
          (w) => entry.title.includes(w) || entry.edition?.includes(w) ||
            entry.artist.includes(w) || entry.album.includes(w),
        )
      )
        matches.push(entry.track)
      if (matches.length === searchLimit) break
    }
    return matches
  }
  return { match, search }
}

export async function matchPlaylist(index, rows, options = {}) {
  const results = []
  await visit(rows, (row) => results.push(index.match(row)), options)
  return results
}
