import { createPlaylistIndex, matchCandidates, matchPlaylist } from './playlistMatch.mjs'

const MAX_QUERIES = 20

export const group = (entry) =>
  entry.excluded ? 'skip' : entry.track ? 'ready' : entry.candidates.length ? 'review' : 'missing'

// A batch always prefers rows not yet searched. Once all eligible rows have
// been tried, rotate through unresolved queries, oldest attempt first.
export function planBatch(entries) {
  const fresh = new Set()
  const retry = new Map()
  let attempted = false
  for (const entry of entries) {
    const { query } = entry.row
    attempted ||= !!entry.attempt
    if (!query || group(entry) !== 'missing') continue
    if (entry.attempt) retry.set(query, entry.attempt)
    else fresh.add(query)
    if (fresh.size === MAX_QUERIES) break
  }
  const phrases = fresh.size
    ? [...fresh]
    : [...retry.keys()].sort((a, b) => retry.get(a) - retry.get(b)).slice(0, MAX_QUERIES)
  const batches = new Map(phrases.map((query) => [query, []]))
  if (batches.size) {
    entries.forEach((entry, i) => {
      if (group(entry) === 'missing') batches.get(entry.row.query)?.push(i)
    })
  }
  return {
    label: fresh.size ? (attempted ? 'nextBatch' : 'online') : 'retry',
    groups: [...batches].map(([query, indices]) => ({ query, indices })),
  }
}

export function unmatchedText(entries, missing) {
  const lines = []
  entries.forEach((entry, index) => {
    if (entry.track || entry.excluded) return
    // A numeric prefix keeps pasted rows inert in spreadsheet applications.
    lines.push(index + 1 + '. ' + (entry.row.query || missing))
  })
  return lines.join('\n')
}

// Bound even a single query with thousands of identical rows. Preserve the
// original row numbers, and commit all matches for one query together.
export async function resolveBatch(entries, indices, tracks, attempt, signal) {
  const next = entries.slice()
  const matches =
    tracks &&
    (await matchPlaylist(
      indices.length > 10
        ? await createPlaylistIndex(tracks, { signal })
        : { match: (row) => matchCandidates(row, tracks) },
      indices.map((i) => entries[i].row),
      { signal },
    ))
  indices.forEach((i, j) => {
    next[i] = { ...entries[i], ...matches?.[j], attempt, failed: !tracks }
  })
  return next
}

let nextQueryAt = 0

export async function searchCatalog(call, query, signal) {
  signal.throwIfAborted()
  const wait = nextQueryAt - performance.now()
  if (wait > 0) {
    await new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        signal.removeEventListener('abort', abort)
        resolve()
      }, Math.ceil(wait))
      const abort = () => {
        clearTimeout(timer)
        reject(signal.reason)
      }
      signal.addEventListener('abort', abort, { once: true })
    })
  }
  signal.throwIfAborted()
  nextQueryAt = performance.now() + 1000
  // The host transport cannot retract a sent request. Never accept its
  // response after cancellation, and never start the next request.
  try {
    const result = await call('search', query, 0)
    if (!Array.isArray(result?.tracks)) return null
    return result.tracks.filter((track) => track?.id && track.title && !track.unavailable).slice(0, 30)
  } catch {
    return null
  } finally {
    signal.throwIfAborted()
  }
}
