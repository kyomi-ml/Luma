import { albumCard, createLocalCatalog } from './localCatalog.mjs'
import { labels } from './reindexTags.mjs'

export const bulkFields = {
  album: 'Альбом',
  albumArtist: labels.albumArtist,
  artist: 'Исполнитель',
  year: labels.year,
  discNumber: labels.discNumber,
  trackNumber: labels.trackNumber,
}
const keys = Object.keys(bulkFields)
const numeric = new Set(['year', 'discNumber', 'trackNumber'])
const valid = (key, value) =>
  numeric.has(key)
    ? Number.isSafeInteger(value) && value > 0 && value <= 9999
    : typeof value === 'string' &&
      value.trim().length > 0 &&
      value.length <= 256 &&
      !/[\x00-\x1f]/.test(value)

// The sequence follows the user's selection order and restarts on each disc of each release.
export function planTags(selected, draft) {
  const values = {}
  for (const key of keys) {
    const raw = draft[key]?.trim()
    if (!raw) continue
    const value = numeric.has(key) && /^\d+$/.test(raw) ? Number(raw) : raw
    if (!valid(key, value)) throw Error('Проверьте теги. Числа должны быть целыми от 1 до 9999.')
    values[key] = value
  }
  const plan = []
  const seen = new Set()
  const counters = new Map()
  for (const before of selected) {
    if (!before.file || seen.has(before.file)) throw Error('Проверьте выбор файлов.')
    seen.add(before.file)
    const after = { ...before, ...values }
    if (values.trackNumber) {
      const disc = JSON.stringify([albumCard(after)?.id, after.discNumber || 1])
      const number = counters.get(disc) ?? values.trackNumber
      if (number > 9999) throw Error('Номер трека превышает 9999. Уменьшите начальный номер.')
      after.trackNumber = number
      counters.set(disc, number + 1)
    }
    const fields = keys.filter((key) => before[key] !== after[key])
    if (fields.length) plan.push({ before, after, fields })
  }
  return plan
}

// Device files remain the source for playback queues, sharing, rescanning and export.
// Only display and catalog navigation see the personal tags.
export function personalLibrary(base, tags) {
  const original = new WeakMap()
  const edits = new Map()
  const files =
    !tags || !Object.keys(tags).length
      ? base
      : base.map((track, i) => {
          const entry = track.file && Object.hasOwn(tags, track.file) && tags[track.file]
          if (!entry?.patch || entry.digest !== track.digest) return track
          const changes = {}
          for (const key of keys) {
            const value = entry.patch[key]
            if (valid(key, value)) changes[key] = value
          }
          const row = { ...track, ...changes }
          edits.set(i, row)
          original.set(row, track)
          return row
        })
  const source = (track) => original.get(track) || track

  // The native index covers shared tags. Re-evaluate only overrides and preserve the original order.
  function reconcile(indices, query, ranked = false) {
    if (!edits.size) return indices.map((i) => base[i])
    const matches = new Set(createLocalCatalog([...edits.values()]).search('tracks', query))
    const slots = indices.filter((i) => !edits.has(i))
    if (ranked) {
      const personal = [...edits].filter(([, row]) => matches.has(row))
      const key = query.trim().toLowerCase().replaceAll('ё', 'е')
      const exact = (row) => row.title?.toLowerCase().replaceAll('ё', 'е') === key
      return [...personal.filter(([, row]) => exact(row)).map(([i]) => base[i]),
        ...slots.map((i) => base[i]), ...personal.filter(([, row]) => !exact(row)).map(([i]) => base[i])]
    }
    for (const [i, row] of edits) if (matches.has(row)) slots.push(i)
    return slots.sort((a, b) => a - b).map((i) => base[i])
  }

  function save(plan) {
    const current = new Set(files)
    const entries = new Map(Object.entries(tags || {}))
    for (const { before, after } of plan) {
      if (!current.has(before)) throw Error('Медиатека изменилась. Выберите треки заново.')
      const track = source(before)
      const patch = {}
      for (const key of keys) {
        if (after[key] !== track[key] && valid(key, after[key])) patch[key] = after[key]
      }
      if (Object.keys(patch).length) entries.set(track.file, { digest: track.digest, patch })
      else entries.delete(track.file)
    }
    return Object.fromEntries(entries)
  }
  return { files, source, reconcile, save }
}
