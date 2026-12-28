import { filenameTitle, mediaCover, mediaText } from './mediaState.mjs'
import { importQuery, matchCandidates } from './playlistMatch.mjs'
import { fingerprint, normalize } from './library.mjs'

const day = 86400000
const catalogId = (id) => typeof id === 'string' && /^[1-9]\d{0,17}$/.test(id)

export function fileMatchProfile(account, settings) {
  return account?.uid && !account.offline && !settings.privateMode && settings.autoFileMetadata !== false
    ? String(account.uid)
    : ''
}

// Never turn a basename, opaque file key, URL, or lyrics into a search.
// The library tag editor marks explicitly entered titles as trusted metadata.
export function fileQuery(track) {
  if (typeof track?.file !== 'string' || !track.file || track.file.startsWith('cloud-') || !track.digest || filenameTitle(track) ||
      !Number.isFinite(track.seconds) || track.seconds <= 0 || !mediaText(track.artist)) return ''
  const query = importQuery(track)
  return query && query !== importQuery({ title: track.title }) ? query : ''
}

// A basename is never sent to search. An untagged "artist — title" may only
// match an existing, unambiguous entry from this profile's likes or chart.
function namedRecording(track) {
  if (track?.titleFromFile !== true || typeof track.title !== 'string' || track.title.length > 250) return
  const parts = track.title.split(/ +[-–—] +/)
  if (parts.length !== 2) return
  const [artist, title] = parts
  if (track.artist && track.artist !== 'Локальный файл' && normalize(track.artist) !== normalize(artist)) return
  const parsed = { ...track, artist, title, titleFromFile: false }
  if (fileQuery(parsed)) return parsed
}

async function knownIndex(sources, signal) {
  const index = new Map()
  let until = performance.now() + 6
  for (const source of sources) {
    for (const track of source) {
      if (performance.now() >= until) {
        await new Promise((resolve) => setTimeout(resolve, 0))
        signal.throwIfAborted()
        until = performance.now() + 6
      }
      if (!catalogId(track?.id) || track.file || track.audio || track.unavailable) continue
      const key = fingerprint(track)
      if (!index.has(key)) index.set(key, [])
      const group = index.get(key)
      if (group.length <= 30) group.push(track)
    }
  }
  return index
}

function details(track) {
  if (!catalogId(track?.id)) return null
  const info = { id: track.id }
  const cover = mediaCover(track.cover)
  if (cover) info.cover = cover
  for (const key of ['album', 'genre']) {
    const label = mediaText(track[key])
    if (label) info[key] = label
  }
  if (Number.isInteger(track.year) && track.year >= 1000 && track.year <= 9999) info.year = track.year
  return info
}

export function fileMatch(local, results) {
  const candidates = results.filter((t) => catalogId(t?.id) && Number.isFinite(t.seconds) && t.seconds > 0)
  const { track } = matchCandidates({ ...local, duration: local.seconds }, candidates)
  return details(track)
}

// A digest identifies the bytes, but manual corrections can change which
// recording those bytes represent without changing the file.
function revision(t) {
  const title = filenameTitle(t) ? fingerprint(namedRecording(t) || {}) : t.title
  return JSON.stringify([t.digest, title, t.titleFromFile, t.artist, t.album, t.seconds, t.version, t.explicit, t.live])
}

export function displayMatch(track, entry) {
  if (!entry?.match || entry.revision !== revision(track)) return track
  const match = details(entry.match)
  if (!match) return track
  const result = { ...track, lyricCatalogId: match.id }
  if (track.titleFromFile) {
    const parsed = namedRecording(track)
    if (!parsed) return track
    result.title = parsed.title
    if (!track.artist || track.artist === 'Локальный файл') result.artist = parsed.artist
  }
  for (const key of ['cover', 'album', 'genre', 'year']) {
    if (!result[key] && match[key]) result[key] = match[key]
  }
  return result
}

export function lyricCatalogId(track) {
  if (!track?.file) return track?.id
  return catalogId(track.lyricCatalogId) ? track.lyricCatalogId : null
}

export function lyricDefault(track, catalog = lyricCatalogId(track)) {
  if (!track?.file) return track?.audio ? 'original' : 'catalog'
  return catalog && !track.lyrics?.trim?.() ? 'catalog' : 'embedded'
}

// The shared catalog reader spaces requests one second apart. Bound an
// automatic pass and yield even when a large library consists of cache hits.
export async function matchFiles({ files, selected, previous, owned, signal, search, publish, known = [] }) {
  const entries = new Map(Object.entries(previous || {}))
  const current = selected && files.find((t) => t.file === selected)
  let pending = 0, attempts = 0, emitted = false, index
  function flush() {
    if (!pending) return
    signal.throwIfAborted()
    while (entries.size > 4096) entries.delete(entries.keys().next().value)
    publish(Object.fromEntries(entries))
    emitted = true
    pending = 0
  }
  let until = performance.now() + 6
  for (let i = current ? -1 : 0; i < files.length && attempts < 120; i++) {
    if (i % 64 === 0 && performance.now() >= until) {
      await new Promise((resolve) => setTimeout(resolve, 0))
      until = performance.now() + 6
    }
    signal.throwIfAborted()
    // The picker prepends new tracks. A committed folder scan appends them.
    const file = i < 0 ? current : files[i % 2 ? files.length - (i + 1) / 2 : i / 2]
    if (!owned.has(file.file) || (i >= 0 && current === file)) continue
    const cached = entries.get(file.file)
    if (cached && revision(file) === cached.revision && Date.now() - cached.at < (cached.match ? 30 : 1) * day)
      continue
    if (file.cover && file.lyrics && file.album && file.genre && file.year) continue
    let match
    if (filenameTitle(file)) {
      const named = namedRecording(file)
      if (!named) continue
      index ??= await knownIndex(known, signal)
      const candidates = index.get(fingerprint(named))
      if (!candidates || candidates.length > 30) continue
      match = fileMatch(named, candidates)
      if (!match) continue
      attempts++
    } else {
      const query = fileQuery(file)
      if (!query) continue
      attempts++
      const result = await search(query, signal)
      signal.throwIfAborted()
      if (!result) break // Provider outage or rate limit. Leave the last good data intact.
      match = fileMatch(file, result)
    }
    entries.delete(file.file)
    entries.set(file.file, { revision: revision(file), at: Date.now(), match })
    pending++
    if ((!emitted && match) || pending >= 8) flush()
  }
  flush()
}
