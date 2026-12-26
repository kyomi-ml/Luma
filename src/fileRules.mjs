import { normalize } from './library.mjs'

export const fields = { title: 'Название', artist: 'Исполнитель', album: 'Альбом' }
export const categories = {
  all: 'Все файлы',
  duplicates: 'Похожие',
  artwork: 'Без обложки',
  tags: 'Неполные теги',
}
export const emptyFileRule = { category: 'all', query: '', duration: 0 }

const clean = (value) => (typeof value === 'string' ? value.trim() : '')
export function tagsOf(track) {
  const artist = clean(track.artist)
  return {
    title: clean(track.title),
    artist: artist === 'Локальный файл' ? '' : artist,
    album: clean(track.album),
  }
}

export function tagPatch(track, values) {
  const before = tagsOf(track)
  const patch = {}
  for (const key of Object.keys(fields)) {
    const value = values[key].trim()
    if (value !== before[key]) patch[key] = value
  }
  if ('title' in patch && track.titleFromFile) patch.titleFromFile = false
  return patch
}

export function missingTags(track) {
  const tags = tagsOf(track)
  return Object.keys(fields).filter((key) => !tags[key] || (key === 'title' && track.titleFromFile))
}

// Rebuild only while the dialog is open. Yield between batches so playback and typing stay responsive.
export async function indexFiles(files, signal) {
  const rows = []
  const first = new Map()
  const groups = []
  let start = performance.now()
  for (const track of files) {
    if (rows.length % 256 === 0) {
      if (performance.now() - start > 6) {
        await new Promise((resume) => setTimeout(resume, 0))
        start = performance.now()
      }
      if (signal?.aborted) return null
    }
    const tags = tagsOf(track)
    const title = normalize(tags.title)
    const artist = normalize(tags.artist)
    const row = {
      track,
      text: [title, artist, normalize(tags.album), normalize(track.format)].join(' '),
      incomplete: !tags.title || !!track.titleFromFile || !tags.artist || !tags.album,
    }
    rows.push(row)
    // Files without an artist need a matching duration as well as a matching title.
    if (!title || (!artist && !(track.seconds > 0))) continue
    const key = (artist || '@' + Math.round(track.seconds * 1000)) + '|' + title
    const seen = first.get(key)
    if (!seen) first.set(key, row)
    else if (Array.isArray(seen)) seen.push(row)
    else {
      const pair = [seen, row]
      first.set(key, pair)
      groups.push(pair)
    }
  }
  return { rows, duplicates: groups.flat() }
}

export function selectFiles(index, { category, query, duration }) {
  if (!index) return []
  const terms = normalize(query).split(' ').filter(Boolean)
  const source = category === 'duplicates' ? index.duplicates : index.rows
  const tracks = []
  for (const { track, text, incomplete } of source) {
    if (category === 'artwork' && clean(track.cover)) continue
    if (category === 'tags' && !incomplete) continue
    if (duration && !(track.seconds > 0 && track.seconds <= duration * 60)) continue
    if (terms.every((term) => text.includes(term))) tracks.push(track)
  }
  return tracks
}
