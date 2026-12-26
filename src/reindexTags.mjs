// Only add fields not editable in the original library. Even an intentionally
// empty artist, album or title must survive a reread of the audio tags.
export const labels = {
  albumArtist: 'Исполнитель альбома',
  compilation: 'Сборник',
  discNumber: 'Диск',
  trackNumber: 'Номер трека',
  year: 'Год',
  mbReleaseId: 'Идентификатор издания',
}
const fields = Object.keys(labels)

export async function readMissingTags(files, read, signal, progress) {
  const patches = new Map()
  const counts = {}
  let skipped = 0
  for (let i = 0; i < files.length; i += 8) {
    signal.throwIfAborted()
    const batch = files.slice(i, i + 8)
    const results = await read(batch.map((t) => t.file))
    signal.throwIfAborted()
    if (!Array.isArray(results) || results.length !== batch.length)
      throw Error('Получены неполные данные. Повторите проверку.')
    batch.forEach((track, n) => {
      const tags = results[n]
      if (!tags) {
        skipped++
        return
      }
      const additions = {}
      for (const field of fields) {
        if (track[field] != null || tags[field] == null) continue
        additions[field] = tags[field]
        counts[field] = (counts[field] || 0) + 1
      }
      if (Object.keys(additions).length) patches.set(track.id, { track, additions })
    })
    progress(i + batch.length)
  }
  return { patches, counts, skipped }
}

export function mergeMissingTags(files, { patches }) {
  let changed = 0
  const next = files.map((track) => {
    const row = patches.get(track.id)
    if (!row || row.track.file !== track.file || row.track.digest !== track.digest) return track
    const additions = {}
    for (const key of fields) {
      if (track[key] == null && row.additions[key] != null) additions[key] = row.additions[key]
    }
    if (!Object.keys(additions).length) return track
    changed++
    return { ...track, ...additions }
  })
  return { files: next, changed }
}
