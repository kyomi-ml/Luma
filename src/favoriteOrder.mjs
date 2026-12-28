export function setFavorite(items, track, value) {
  const others = items.filter(item => item.id !== track.id)
  return value ? [track, ...others] : others
}

// Prefer a fresh catalogue row over a historical copy. Local-only additions
// keep their place. An older response must not reverse an in-flight write.
export function favoriteOrder(remote, local, changes = [], oldestFirst = false) {
  const byId = new Map()
  for (const track of remote) if (track?.id && !byId.has(track.id)) byId.set(track.id, track)
  const own = []
  for (const track of local) {
    if (!track?.id || byId.has(track.id)) continue
    own.push(track)
    byId.set(track.id, track)
  }
  const front = []
  for (const { track, on } of changes) {
    byId.delete(track.id)
    if (on) front.unshift(track)
  }
  const ordered = [...byId.values()]
  if (own.some(t => Number.isSafeInteger(t.likedAt))) {
    // When older imports lack timestamps, use storage order as their only
    // reliable ordering, with dated personal additions at the front.
    ordered.sort((a, b) => (Number(b.likedAt) || 0) - (Number(a.likedAt) || 0))
  }
  const rows = [...front, ...ordered]
  return oldestFirst ? rows.reverse() : rows
}
