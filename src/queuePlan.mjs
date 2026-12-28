import { fresh } from './library.mjs'

export const reasons = {
  similar: 'Похоже на предыдущую запись',
  wave: 'Автопродолжение волны',
  chart: 'Из чарта · нет похожих записей',
  library: 'Из «Моих файлов»',
  catalog: 'Из чарта Яндекс Музыки',
}

export function localContinuation(settings) {
  const choice = settings.localContinuation
  return choice === 'stop' || choice === 'catalog' ? choice : 'library'
}

export function continuationSource(active, settings, wave) {
  if (!settings.autoplay || !active) return 'stop'
  if (active.file || String(active.id).startsWith('local-')) return localContinuation(settings)
  return wave ? 'wave' : 'similar'
}

export async function planContinuation({ source, active, files, queue, journal, days, chart, recommend }) {
  if (source === 'library') {
    // Keep at most twelve candidates per group even for very large collections.
    const queued = new Set(queue.map((t) => t.id))
    queued.add(active.id)
    const artist = [],
      genre = [],
      other = []
    for (const t of fresh(files, journal, days)) {
      if (!t?.file || !t.id || t.unavailable || queued.has(t.id) || String(t.file).startsWith('cloud-'))
        continue
      const group =
        active.artist && t.artist === active.artist
          ? artist
          : active.genre && t.genre === active.genre
            ? genre
            : other
      if (group.length < 12) group.push(t)
      if (artist.length === 12) break
    }
    return { reason: source, rows: [...artist, ...genre, ...other].slice(0, 12) }
  }
  if (!['catalog', 'wave', 'similar'].includes(source)) return { reason: 'stop', rows: [] }
  const eligible = (list) =>
    fresh(list, journal, days).filter((t) => t?.id && !t.unavailable && t.id !== active.id)
  if (source === 'wave' || source === 'similar') {
    try {
      const rows = eligible(await recommend(source, active.id))
      if (rows.length) return { reason: source, rows }
    } catch {}
  }
  return {
    reason: source === 'catalog' ? 'catalog' : 'chart',
    rows: eligible(chart)
      .sort(() => Math.random() - 0.5)
      .slice(0, 12),
  }
}

export function addManual(queue, index, item, next) {
  const at = next ? index + 1 : queue.length
  const copy = { ...item, queuedByHand: true }
  delete copy.suggestion
  return [...queue.slice(0, at), copy, ...queue.slice(at)]
}

export function insertBatch(queue, index, rows, { radio = false, append = false } = {}) {
  const block = rows
    .filter((t) => t?.id && !t.unavailable)
    .map((t) => {
      if (radio) return { ...t, suggestion: 'wave', queuedByHand: false }
      const copy = { ...t, queuedByHand: true }
      delete copy.suggestion
      return copy
    })
  if (!block.length) return null
  let start = append || !queue.length ? queue.length : index + 1
  if (radio) while (queue[start]?.queuedByHand) start++
  const end = start + block.length
  return {
    queue: [...queue.slice(0, start), ...block, ...queue.slice(start)],
    start,
    end,
    source: (i) => (i < start ? i : i < end ? -1 : i - block.length),
  }
}

// The user may move, remove or repeat tracks while recommendations are on the way.
export function continueQueue(queue, index, rows, reason, edited = true) {
  if (!queue[index]) return null
  if (edited && index + 1 < queue.length) return { queue, index: index + 1 }
  const offered = rows.filter((t) => t?.id && !t.unavailable && t.id !== queue[index].id).slice(0, 1)
  if (!offered.length) return null
  const added = offered.map((t) => ({ ...t, suggestion: reason, queuedByHand: false }))
  // Keep the entire manual list. Only old auto-generated entries have a retention limit.
  const kept = []
  for (let i = 0; i < queue.length; i++) {
    const t = queue[i]
    if (queue.length <= 200 || i === index || i >= queue.length - 160 || !t.suggestion || t.queuedByHand)
      kept.push(i)
  }
  return {
    queue: [...kept.map((i) => queue[i]), ...added],
    index: kept.length,
    previousSlot: kept.indexOf(index),
    source: (i) => kept[i] ?? -1,
  }
}

export function moveQueue(queue, index, from, to) {
  if (!queue[from] || (from === index && to === null) || (to !== null && !queue[to]) || from === to)
    return null
  const entries = queue.slice()
  const [item] = entries.splice(from, 1)
  if (to !== null) {
    const moved = { ...item, queuedByHand: true }
    delete moved.suggestion
    entries.splice(to, 0, moved)
  }
  const afterRemoval = index - Number(from < index)
  return {
    index: from === index ? to : afterRemoval + Number(to !== null && to <= afterRemoval),
    queue: entries,
    source(i) {
      if (i === to) return from
      const old = i - Number(to !== null && i > to)
      return old + Number(old >= from)
    },
  }
}
