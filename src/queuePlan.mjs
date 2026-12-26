export const reasons = {
  similar: 'Похоже на предыдущую запись',
  wave: 'Автопродолжение волны',
  chart: 'Из чарта · нет похожих записей',
}

export function addManual(queue, index, item, next) {
  const at = next ? index + 1 : queue.length
  const copy = { ...item, queuedByHand: true }
  delete copy.suggestion
  return [...queue.slice(0, at), copy, ...queue.slice(at)]
}

// The user may move, remove or repeat tracks while recommendations are on the way.
export function continueQueue(queue, index, rows, reason, edited = true) {
  if (!queue[index]) return null
  if (edited && index + 1 < queue.length) return { queue, index: index + 1 }
  const offered = rows.filter((t) => t?.id && !t.unavailable && t.id !== queue[index].id).slice(0, 1)
  if (!offered.length) return null
  const added = offered.map((t) => ({ ...t, suggestion: reason, queuedByHand: false }))
  // Keep the entire manual list. Only old auto-generated entries have a retention limit.
  const history =
    queue.length > 200
      ? queue.filter((t, i) => i >= queue.length - 160 || !t.suggestion || t.queuedByHand)
      : queue
  return { queue: [...history, ...added], index: history.length }
}

export function moveQueue(queue, index, from, to) {
  if (!queue[from] || (from === index && to === null)) return null
  const entries = queue.map((track, key) => ({ track, key }))
  const [item] = entries.splice(from, 1)
  if (to !== null) {
    item.track = { ...item.track, queuedByHand: true }
    delete item.track.suggestion
    entries.splice(to, 0, item)
  }
  return { index: entries.findIndex((x) => x.key === index), queue: entries.map((x) => x.track) }
}
