import { createHash } from 'node:crypto'
import { DIGEST, parseState } from '../cloud/input.mjs'

// A personal recording has different local keys on different PCs. Only its
// server digest is portable. Track order and repeated occurrences are meaningful.
function fingerprint(list) {
  const values = list.tracks.map((t) => [
    t.fileId || null,
    t.fileId ? null : t.id,
    t.title,
    t.artist,
    t.seconds,
  ])
  return createHash('sha256')
    .update(JSON.stringify([list.title, values]))
    .digest('hex')
}

export function cloudTracks(rows, owned, available, yandex) {
  const tracks = []
  for (const t of rows) {
    const row = { title: t.title || 'Без названия', artist: t.artist ?? '', seconds: t.seconds ?? 0 }
    if (t.file) {
      const digest = t.digest
      if (!DIGEST.test(digest)) return
      if (t.file !== 'cloud-' + digest && owned.get(t.file) !== digest) return
      if (yandex?.has(digest)) tracks.push({ ...row, id: yandex.get(digest) })
      else if (available.has(digest)) tracks.push({ ...row, id: 'personal-' + digest, fileId: digest })
      else return
    } else {
      if (t.id == null || /^(local-|personal-|cloud-)/.test(t.id)) return
      tracks.push({ ...row, id: String(t.id) })
    }
  }
  return tracks
}

function localVersion(list, owned, available, yandex) {
  const tracks = cloudTracks(list.tracks, owned, available, yandex)
  if (!tracks) return
  // An imported conflict gets a local-only title suffix. Renaming or editing
  // the copy through the playlist editor creates a regular new version.
  const title =
    list.cloudTitle && list.title === list.cloudTitle + ' · из облака' ? list.cloudTitle : list.title
  const candidate = { id: String(list.id), title, tracks }
  try {
    parseState({ playlists: [candidate], queue: [] }, available)
    return candidate
  } catch {
    return
  }
}

function uniqueId(ids, id) {
  let key = id
  for (let i = 2; ids.has(key); i++) key = id + '-' + i
  ids.add(key)
  return key
}

// Playlist exchange is additive and never writes a different queue or seek point.
export function planPlaylists({ state, playlists, available, owned, seen, yandex }) {
  if (!Number.isSafeInteger(state?.revision) || state.revision < 0 || !Array.isArray(playlists))
    throw Error('Не удалось проверить версию плейлистов. Обновите облако.')
  const data = JSON.parse(parseState(state.data, available))
  const ids = new Set(data.playlists.map((l) => l.id))
  const localIds = new Set(playlists.map((l) => String(l.id)))
  const names = new Set(playlists.map((l) => l.title))
  const remote = new Map(data.playlists.map((list) => [fingerprint(list), list]))
  const local = new Map()
  const incoming = []
  let sent = 0,
    skipped = 0,
    conflicts = 0
  for (const list of playlists) {
    if (list.shared) continue
    const version = localVersion(list, owned, available, yandex)
    if (!version) {
      skipped++
      continue
    }
    const hash = fingerprint(version)
    local.set(hash, version)
    if (seen.has(hash) || remote.has(hash)) continue
    if (data.playlists.length >= 1000)
      throw Error(
        'В облаке можно хранить до 1000 плейлистов. Проверьте копии и сохраните нужные списки вручную.',
      )
    version.id = uniqueId(ids, ids.has(version.id) ? 'sync-' + hash : version.id)
    data.playlists.push(version)
    remote.set(hash, version)
    sent++
  }
  const confirmed = []
  for (const [hash, list] of remote) {
    if (local.has(hash) || seen.has(hash)) {
      confirmed.push(hash)
      continue
    }
    const conflict = localIds.has(list.id) || names.has(list.title)
    if (conflict) conflicts++
    names.add(list.title)
    incoming.push({
      id: uniqueId(localIds, 'cloud-list-' + hash),
      title: conflict ? list.title + ' · из облака' : list.title,
      ...(conflict && { cloudTitle: list.title }),
      tracks: list.tracks,
    })
  }
  // No acknowledgement until a later pass observes the copy persisted in
  // the local SQLite profile. Closing mid-transfer must not lose an import.
  for (const hash of local.keys()) if (seen.has(hash) && !remote.has(hash)) confirmed.push(hash)
  if (sent) parseState(data, available)
  return { data, confirmed, incoming, sent, skipped, conflicts }
}
