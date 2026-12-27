// The fast path keeps the exact position, even for [A,B,A]. A filtered or
// reloaded list can be a new array, so match the same occurrence of the id.
export function activeSlot(rows, queue, index) {
  if (rows === queue) return index
  const active = queue[index]
  if (!active) return -1
  let occurrence = 0
  for (let i = 0; i < index; i++) {
    if (queue[i]?.id === active.id) occurrence++
  }
  for (let i = 0; i < rows.length; i++) {
    if (rows[i].id === active.id && occurrence-- === 0) return i
  }
  return -1
}

// Sharing a playlist gives no rights to the owner's cloud. Only the current
// profile's own offline/remote library and device files are usable.
export function sharedTracks(tracks, files, offline = [], remote = []) {
  const missing = new Set()
  if (!tracks.some((t) => t.file?.startsWith('cloud-'))) return { tracks, available: tracks, missing }
  const byDigest = new Map()
  for (const t of files) {
    if (t.file && !t.file.startsWith('cloud-') && t.digest) byDigest.set(t.digest, t)
  }
  const own = new Set(offline)
  for (const t of remote) if (!t.localOnly) own.add(t.id)
  const rows = tracks.map((t) => {
    if (!t.file?.startsWith('cloud-')) return t
    const digest = t.file.slice(6)
    if (/^[0-9a-f]{64}$/.test(digest)) {
      if (byDigest.has(digest)) return byDigest.get(digest)
      if (own.has(digest)) return t
    }
    missing.add(t)
    return t
  })
  return { tracks: rows, available: rows.filter((t) => !missing.has(t)), missing }
}
