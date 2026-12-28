import { DatabaseSync } from 'node:sqlite'
import { join } from 'node:path'
import { stamp, uploadAudio } from './export.mjs'

class TransferError extends Error {}
const trackId = /^(?:\d{1,18}|[a-f\d]{8}-(?:[a-f\d]{4}-){3}[a-f\d]{12})$/i

// Keep receipts on this PC. Never persist file paths, access tokens or signed upload URLs.
export function yandexLibrary(folder, getClient, files) {
  const database = join(folder, 'yandex-uploads.sqlite')
  function open() {
    const db = new DatabaseSync(database)
    db.exec(`CREATE TABLE IF NOT EXISTS destinations(uid TEXT PRIMARY KEY, kind TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS receipts(
        uid TEXT NOT NULL, digest TEXT NOT NULL, kind TEXT NOT NULL, track TEXT NOT NULL,
        accepted INTEGER NOT NULL, PRIMARY KEY(uid,digest))`)
    return db
  }
  function inventory(uid, automatic) {
    const db = open()
    try {
      const rows = db.prepare('SELECT digest AS id, accepted, track FROM receipts WHERE uid=?').all(uid)
      const uncertain = rows.filter((entry) => !entry.accepted).length
      return { files: automatic ? rows : rows.filter((entry) => entry.accepted), uncertain }
    } finally {
      db.close()
    }
  }
  function links(uid, digests) {
    const result = new Map()
    if (!digests.size) return result
    const db = open()
    try {
      const read = db.prepare('SELECT track FROM receipts WHERE uid=? AND digest=? AND accepted=1')
      for (const digest of digests) {
        const row = read.get(uid, digest)
        if (row && trackId.test(row.track)) result.set(digest, row.track)
      }
      return result
    } finally {
      db.close()
    }
  }
  async function upload({ uid, path, id, info, q, signal }) {
    const client = getClient()
    const current = () =>
      !signal.aborted && client === getClient() && String(client?.accountUid) === uid && files[q.key] === path
    if (q.destination !== 'yandex' || !current() || (q.automatic && !q.digest))
      throw Error('Проверьте профиль и разрешение на загрузку в Яндекс Музыку.')
    const db = open()
    try {
      const receipt = db.prepare('SELECT accepted FROM receipts WHERE uid=? AND digest=?').get(uid, id)
      if (receipt?.accepted) return { id, existing: true }
      if (receipt && (q.automatic || !q.retryUnconfirmed))
        throw new TransferError('Проверьте незавершённую загрузку в Яндекс Музыке.')
      const session = client.withOptions({ signal, deadline: 15000, retries: 0 })
      const destination = db.prepare('SELECT kind FROM destinations WHERE uid=?').get(uid)
      let playlist
      if (destination) {
        const lists = await session.usersPlaylistsList()
        playlist = lists.find((row) => String(row.kind) === destination.kind)
        if (playlist?.trackCount >= 10000) playlist = null
      }
      if (!current()) throw Error()
      // Only reuse a playlist created by this installation. A same-name public
      // playlist is never a suitable substitute, even if the user owns it.
      if (!playlist) playlist = await session.usersPlaylistsCreate('noctlume · Мои файлы', 'private')
      if (!current() || !playlist || !/^\d{1,18}$/.test(String(playlist.kind)) ||
          String(playlist.owner?.uid ?? playlist.uid) !== uid || playlist.visibility !== 'private')
        throw new TransferError('Проверьте приватность плейлиста «noctlume · Мои файлы» в Яндекс Музыке.')
      const kind = String(playlist.kind)
      db.prepare('INSERT OR REPLACE INTO destinations VALUES(?,?)').run(uid, kind)
      const item = { file: q.key, title: q.title, artist: q.artist, stamp: stamp(path, info) }
      await uploadAudio(session, kind, item, files, current, {
        signal,
        // A timeout after sending the bytes is ambiguous. A restart must not
        // automatically post them a second time.
        sending(track) {
          if (!trackId.test(track) || !current()) throw Error()
          db.prepare('INSERT OR REPLACE INTO receipts VALUES(?,?,?,?,0)').run(uid, id, kind, track)
        },
        accepted(track) {
          db.prepare('UPDATE receipts SET accepted=1 WHERE uid=? AND digest=? AND track=?').run(uid, id, track)
        },
      })
      return { id }
    } catch (error) {
      if (error instanceof TransferError) throw error
      throw Error('Не удалось загрузить файл в Яндекс Музыку. Проверьте подключение и плейлист.')
    } finally {
      db.close()
    }
  }
  return { inventory, upload, links }
}
