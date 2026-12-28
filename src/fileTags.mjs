import { albumCard, createLocalCatalog, rankedTrackIndices } from './localCatalog.mjs'
import { labels } from './reindexTags.mjs'
import { displayMatch } from './fileMatches.mjs'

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
export function personalLibrary(base, tags, matches) {
  const original = new WeakMap()
  const edits = new Map()
  const files =
    !matches && (!tags || !Object.keys(tags).length)
      ? base
      : base.map((track, i) => {
          const entry = track.file && tags && Object.hasOwn(tags, track.file) && tags[track.file]
          let row = track
          if (entry?.patch && entry.digest === track.digest) {
            row = { ...track }
            for (const key of keys) {
              const value = entry.patch[key]
              if (valid(key, value)) row[key] = value
            }
          }
          if (matches) row = displayMatch(row, matches[track.file])
          if (row === track) return track
          edits.set(i, row)
          original.set(row, track)
          return row
        })
  const source = (track) => original.get(track) || track

  // SQLite sees shared tags. Only its hits and personal overrides need to
  // be ranked again. Return original objects for playback and sharing.
  function reconcile(indices, query, ranked = false) {
    if (!edits.size) return indices.map((i) => base[i])
    const slots = indices.filter((i) => !edits.has(i))
    if (ranked) {
      const hits = rankedTrackIndices(files, query, edits.keys(), slots)
      if (hits) return hits.map((i) => base[i])
    }
    const matches = new Set(createLocalCatalog([...edits.values()]).search('tracks', query))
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
