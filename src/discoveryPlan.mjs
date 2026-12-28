import { fingerprint, normalize } from './library.mjs'

// Explicit/clean editions are one suggestion. Keep other editions, notably
// remixes and concert recordings, whether supplied in title or version.
const edition = /(?:^| )(?:explicit|clean|uncensored|без цензуры|с цензурой|original version)$/u
const identity = (value) =>
  normalize(value)
    .replace(/\b(?:feat|featuring|ft) /g, '')
    .replace(edition, '')
    .trim()
export function discoveryKey(row) {
  const artist = identity(row?.artist)
  let title = identity(row?.title)
  const version = identity(row?.version)
  if (!artist || !title || ['локальный файл', 'неизвестный исполнитель', 'unknown artist'].includes(artist))
    return 'id|' + row?.id
  if (version && !title.endsWith(' ' + version)) title += ' ' + version
  return artist + '|' + title
}

export function previewStart(seconds, analysis) {
  if (!(Number.isFinite(seconds) && seconds > 10)) return 0
  const clip = Math.min(75, seconds * 0.32)
  const first = Number.isFinite(analysis?.first) ? analysis.first : 0
  const end = analysis?.last > first + 8 ? Math.min(seconds, analysis.last) : seconds
  return Math.floor(Math.max(0, Math.min(end - 8, Math.max(first, clip))))
}

export function discoveryOptions(options) {
  const hidden = Array.isArray(options?.hidden) ? options.hidden : []
  return {
    source: ['files', 'catalog'].includes(options?.source) ? options.source : 'all',
    minutes: [3, 5, 10].includes(options?.minutes) ? options.minutes : 0,
    hidden: hidden
      .filter(
        (item) =>
          item &&
          typeof item.key === 'string' &&
          item.key.length <= 640 &&
          typeof item.name === 'string' &&
          item.name.length <= 180,
      )
      .slice(0, 100),
  }
}

export function excludeTrack(options, track) {
  const key = discoveryKey(track)
  const name = [track.artist, track.title].filter(Boolean).join(' — ').slice(0, 180)
  return discoveryOptions({
    ...options,
    hidden: [{ key, name }, ...options.hidden.filter((item) => item.key !== key)],
  })
}

export function historyFinds(history, journal, favorites, mode, one, now = Date.now()) {
  const liked = new Set(favorites.map((t) => t.id))
  const stats = new Map()
  if (mode === 'missed') {
    for (const t of journal) {
      if (t.failed || t.skipped) continue
      const key = fingerprint(t)
      stats.set(key, (stats.get(key) || 0) + 1)
    }
  }
  const cutoff = now - 30 * 86400000
  const heard = new Set()
  const artists = new Set()
  // The journal provides counts. Only actionable entries from the transport
  // history have a source that is safe to play, even after a profile restore.
  const picks = history.filter((t) => {
    if (t.failed || t.unavailable || !t.id || heard.has(t.id)) return false
    heard.add(t.id)
    if (mode === 'long') return t.seconds >= 600
    if (mode === 'forgotten') return t.at < cutoff
    return !liked.has(t.id) && stats.get(fingerprint(t)) >= 3
  })
  if (mode === 'missed') picks.sort((a, b) => stats.get(fingerprint(b)) - stats.get(fingerprint(a)))
  if (mode === 'forgotten') picks.sort((a, b) => a.at - b.at)
  if (!one) return picks
  return picks.filter((t) => {
    const key = normalize(t.artist)
    if (!key) return true
    if (artists.has(key)) return false
    artists.add(key)
    return true
  })
}

// Newest entries come first. Keep that metadata when repairing an older feed
// in which a scheduled check and a manual one both inserted the same album.
export function uniqueReleases(rows) {
  const seen = new Set()
  const unique = rows.filter((item) => {
    const id = item?.id
    if (id == null || seen.has(String(id))) return false
    seen.add(String(id))
    return true
  })
  return unique.length === rows.length ? rows : unique
}

export function artistReleases(artist, albums, seen, now = Date.now()) {
  const known = new Set((artist.known || []).map(String))
  const latest = new Set()
  const fresh = []
  for (const album of albums) {
    if (!album?.id || !album.title) continue
    const id = String(album.id)
    latest.add(id)
    if (known.has(id) || seen.has(id)) continue
    seen.add(id)
    fresh.push({ ...album, id, kind: 'album', artist: album.artist || artist.title, foundAt: now })
  }
  for (const id of known) latest.add(id)
  return { fresh, known: [...latest].slice(0, 800) }
}

// Only public catalogue IDs can cross the recommendation boundary. In
// particular, never turn a local file key or a title into an online query.
const catalogue = (t) => t && !t.file && /^(?:\d{1,18}|[a-f\d]{8}(?:-[a-f\d]{4}){3}-[a-f\d]{12})$/i.test(t.id)
export const onDevice = (t) => !!t?.file && !String(t.file).startsWith('cloud-') && !t.unavailable
export function seedOptions(rows) {
  const keys = new Set(),
    options = []
  for (const row of rows) {
    if (!row?.id || row.unavailable || (!catalogue(row) && !onDevice(row))) continue
    const key = discoveryKey(row)
    if (!keys.has(key)) options.push(row)
    keys.add(key)
    if (options.length === 32) break
  }
  return options
}

const pageSize = 12
const sessionLimit = 240
const yieldTurn = () =>
  globalThis.scheduler?.yield?.() ??
  new Promise((resolve) => (globalThis.setImmediate ?? setTimeout)(resolve, 0))

export function createDiscovery({ options, seeds = [], files, chart, account, journal, noRepeat }) {
  const settings = discoveryOptions(options)
  const selected = seedOptions(seeds).slice(0, 4)
  const catalogueSeeds = selected.filter(catalogue)
  const localSeeds = selected.filter(onDevice)
  const useFiles =
    settings.source === 'files' || (settings.source === 'all' && (!selected.length || localSeeds.length > 0))
  const useCatalogue =
    settings.source === 'catalog' ||
    (settings.source === 'all' && (!selected.length || catalogueSeeds.length > 0))
  let remaining = useFiles ? files.length : 0
  let position = Math.floor(Math.random() * remaining)
  const cutoff = Date.now() - noRepeat * 86400000
  const recent = new Set(noRepeat ? journal.filter((t) => !t.failed && t.at >= cutoff).map(fingerprint) : [])
  const artists = new Set(selected.map((t) => normalize(t.artist)).filter(Boolean))
  const genres = new Set(selected.map((t) => normalize(t.genre)).filter(Boolean))
  const hidden = new Set(settings.hidden.map((item) => item.key))
  const seen = new Set(selected.map(discoveryKey))
  const choices = chart.filter((row) => catalogue(row) && !row.unavailable)
  const state = {
    items: [],
    index: 0,
    selected,
    options: settings,
    complete: false,
    // At most one in-flight metadata page, even on repeated key presses.
    async more(request, signal) {
      signal.throwIfAborted()
      if (state.complete || state.busy) return
      state.busy = true
      try {
        const pages = []
        if (useCatalogue && !catalogueDone) {
          const targets = !last && catalogueSeeds.length ? catalogueSeeds : [last]
          for (const target of targets) {
            signal.throwIfAborted()
            const similar = !!catalogueSeeds.length || !account
            const id = target?.id ?? (similar ? choices[0]?.id : undefined)
            if (similar && !id) {
              catalogueDone = true
              break
            }
            const tracks = await request(similar ? 'similar' : 'wave', id)
            signal.throwIfAborted()
            const rows = tracks.filter(catalogue).slice(0, 40)
            pages.push({ rows, reason: catalogueSeeds.length ? 'seed' : account ? 'wave' : 'chart' })
          }
        }
        const initial = state.items.length
        let next = null
        // Interleave suggestions from separate seeds. Even if one artist
        // fills a page, the others should still be represented in the preview.
        for (let i = 0; i < 40 && state.items.length - initial < pageSize; i++) {
          for (const page of pages) {
            const track = page.rows[i]
            if (track && add(track, page.reason)) next = track
          }
        }
        if (next) last = next
        else if (useCatalogue && !catalogueDone) {
          catalogueDone = true
          for (const track of choices) {
            add(track, 'chart')
            if (state.items.length - initial >= pageSize) break
          }
        }
        // Never allocate or shuffle another copy of a 100k-file library.
        // Scan once from a random offset, yielding on long filtered stretches.
        const target = Math.min(sessionLimit, state.items.length + (next ? 2 : pageSize))
        let scanned = 0
        let lastYield = 0
        while (remaining && state.items.length < target) {
          if (++scanned % 512 === 0 && (scanned === 512 || performance.now() - lastYield >= 5)) {
            await yieldTurn()
            signal.throwIfAborted()
            lastYield = performance.now()
          }
          const track = files[position]
          position = (position + 1) % files.length
          remaining--
          if (!onDevice(track) || (settings.minutes && track.seconds > settings.minutes * 60)) continue
          const reason = artists.has(normalize(track.artist))
            ? 'artist'
            : genres.has(normalize(track.genre))
              ? 'genre'
              : 'library'
          if (selected.length && reason === 'library') continue
          add(track, reason)
        }
        state.complete =
          (!remaining && (!useCatalogue || catalogueDone)) || state.items.length >= sessionLimit
      } finally {
        state.busy = false
      }
    },
  }
  let catalogueDone = false
  let last = null
  function add(track, reason) {
    if (
      state.items.length >= sessionLimit ||
      !track?.id ||
      track.unavailable ||
      (settings.minutes && !(track.seconds > 0 && track.seconds <= settings.minutes * 60))
    )
      return false
    const key = discoveryKey(track)
    if (seen.has(key) || hidden.has(key) || (recent.size && recent.has(fingerprint(track)))) return false
    state.items.push({ track, reason, key })
    seen.add(key)
    return true
  }
  return state
}

// Consume a wheel burst as one gesture. Reset only after inertia has stopped,
// or when a deliberate reversal passes the same threshold.
export function wheelGesture() {
  let last = -Infinity,
    total = 0,
    sign = 0,
    fired = false
  return (delta, now) => {
    if (!Number.isFinite(delta) || !delta) return 0
    if (now - last > 180 || (Math.sign(delta) !== sign && Math.abs(delta) >= 8)) {
      total = 0
      fired = false
      sign = Math.sign(delta)
    }
    last = now
    if (fired) return 0
    total += delta
    if (Math.abs(total) < 28) return 0
    fired = true
    return Math.sign(total)
  }
}
