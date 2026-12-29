import { createHash } from 'node:crypto'
import { parseState } from '../cloud/input.mjs'
import { cloudTracks } from './playlist-sync.mjs'

// Playlist-only changes also increment the shared /state revision. Remember
// the queue we last sent, including the exact occurrence and playback time.
export function queueHead({ queue, position, time }) {
  const rows = queue.map((t) => [t.fileId || null, t.fileId ? null : t.id, t.title, t.artist, t.seconds])
  return createHash('sha256').update(JSON.stringify([rows, position, time])).digest('hex')
}

export async function exchangeQueue(context, head, adopt, api, selectedHead, yandex) {
  const { queue, position, resume, owned } = context
  if (context.privateMode !== false) throw Error('Обмен очередью недоступен в приватном режиме.')
  if (context.tooLarge || queue?.length > 10000)
    throw Error('Для автообмена сократите очередь до 10 000 записей.')
  if (
    !Array.isArray(queue) ||
    !Number.isSafeInteger(position) ||
    !queue[position] ||
    !resume ||
    resume.id !== queue[position].id ||
    !Number.isFinite(resume.time) ||
    resume.time < 0
  )
    throw Error('Нет сохранённой позиции. Включите запоминание позиции и запустите трек.')

  const snapshot = await api('/state')
  if (!Number.isSafeInteger(snapshot.revision) || snapshot.revision < 0)
    throw Error('Обновите облако и повторите.')
  const media = await api('/files')
  const available = new Set(media.files.map((t) => t.id))
  const remote = JSON.parse(parseState(snapshot.data, available))
  const tracks = cloudTracks(queue, new Map(owned), available, yandex)
  if (!tracks)
    throw Error('Для обмена очередью загрузите свои записи в Яндекс Музыку и уберите чужие файлы.')
  let data = { ...remote, queue: tracks, position, time: Math.floor(resume.time * 10) / 10 }
  let canonical = parseState(data, available)
  const next = queueHead(data)
  const current = queueHead(remote)
  // A new PC never takes ownership of an existing queue just by starting.
  // Acknowledgement is only valid for a queue the listener actually selected.
  const sameRows = () => queueHead({ ...data, position: remote.position, time: remote.time }) === current
  const initial = head == null && !remote.queue.length
  const accepted = selectedHead
    ? selectedHead === current && sameRows()
    : initial || head === current || (adopt === snapshot.revision && position === remote.position && sameRows())
  if (!accepted) return { snapshot, status: 'changed' }
  if (next === current) return { snapshot, status: 'current', head: next }
  let revision = snapshot.revision
  for (let attempt = 0; ; attempt++) {
    try {
      const saved = await api('/state', 'PUT', { revision, data })
      if (saved.revision !== revision + 1 || parseState(saved.data, available) !== canonical)
        throw Error('Сервер не подтвердил новую очередь. Обновите облако.')
      return { snapshot: saved, status: 'sent', head: next }
    } catch (error) {
      if (error.code !== 'conflict') throw error
      const latest = await api('/state')
      if (!Number.isSafeInteger(latest.revision) || latest.revision <= revision) throw error
      const update = JSON.parse(parseState(latest.data, available))
      // Rebase at most once on an unrelated playlist edit. Never replay a
      // stale write after another device changed the track, occurrence or time.
      if (attempt || queueHead(update) !== current) return { snapshot: latest, status: 'changed' }
      revision = latest.revision
      data = { ...data, playlists: update.playlists }
      canonical = parseState(data, available)
    }
  }
}
