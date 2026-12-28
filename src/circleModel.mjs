export function circleTracks(tracks) {
  const valid = []
  let omitted = 0
  for (const t of tracks) {
    if (!t || t.file || t.audio || t.unavailable || !/^[1-9]\d{0,17}$/.test(t.id)) {
      omitted++
      continue
    }
    const seconds = Number.isFinite(t.seconds) ? Math.min(604800, Math.max(0, Math.floor(t.seconds))) : 0
    valid.push({ id: String(t.id), seconds })
  }
  return { valid, omitted }
}
export function findItems(list, query) {
  const results = []
  const text = query.toLowerCase().trim()
  for (const item of list) {
    if (!text || [item.title, item.artist].some((s) => s?.toLowerCase().includes(text))) results.push(item)
    if (results.length === 30) break
  }
  return results
}
export function positionValue(value, duration) {
  if (typeof value !== 'string' || !/^\d{1,5}:[0-5]\d$/.test(value)) return null
  const [minute, sec] = value.split(':').map(Number)
  const at = minute * 60 + sec
  return at <= duration ? at : null
}
export function playableSnapshot(targets, items) {
  const lookup = new Map(
    items.filter((t) => t?.id && !t.file && !t.unavailable).map((t) => [String(t.id), t]),
  )
  const rows = []
  const positions = targets.map((t) => (lookup.has(t.id) ? rows.push(lookup.get(t.id)) - 1 : -1))
  return { rows, positions }
}
