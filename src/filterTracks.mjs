export function matchesFilter(t, query) {
  return (typeof t.title === 'string' && t.title.toLowerCase().includes(query)) ||
    (typeof t.artist === 'string' && t.artist.toLowerCase().includes(query)) ||
    (typeof t.album === 'string' && t.album.toLowerCase().includes(query))
}

const allowInput = () => globalThis.scheduler?.yield?.() ?? new Promise((resume) => setTimeout(resume, 0))

// Preserve order and references. A superseded search must never publish a partial list.
export async function filterTracks(rows, text, resolve, { signal, onYield = allowInput } = {}) {
  const query = text.toLowerCase()
  const matches = []
  let until = performance.now() + 5
  for (let i = 0; i < rows.length; i++) {
    if (i && i % 512 === 0 && (i % 16384 === 0 || performance.now() >= until)) {
      await onYield()
      if (signal?.aborted) return null
      until = performance.now() + 5
    }
    const row = rows[i]
    if (matchesFilter(resolve(row), query)) matches.push(row)
  }
  return signal?.aborted ? null : matches
}
