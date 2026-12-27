import { createHash } from 'node:crypto'
import { parseState } from '../cloud/input.mjs'
import { cloudTracks } from './playlist-sync.mjs'

// Playlist-only changes also increment the shared /state revision. Remember
// the queue we last sent, including the exact occurrence and playback time.
export function queueHead({ queue, position, time }) {
  const rows = queue.map((t) => [t.fileId || null, t.fileId ? null : t.id, t.title, t.artist, t.seconds])
  return createHash('sha256').update(JSON.stringify([rows, position, time])).digest('hex')
}

export async function exchangeQueue(context, head, adopt, api) {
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
  const tracks = cloudTracks(queue, new Map(owned), available)
  if (!tracks)
    throw Error('Для обмена очередью загрузите свои записи в облако и уберите чужие файлы.')
  const data = { ...remote, queue: tracks, position, time: Math.floor(resume.time * 10) / 10 }
  const canonical = parseState(data, available)
  const next = queueHead(data)
  const current = queueHead(remote)
  // A new PC never takes ownership of an existing queue just by starting.
  // Acknowledgement is only valid for a queue the listener actually selected.
  const accepted =
    adopt === snapshot.revision &&
    position === remote.position &&
    queueHead({ ...data, time: remote.time }) === current
  const initial = head == null && !remote.queue.length
  if (!initial && head !== current && !accepted) return { snapshot, status: 'changed' }
  if (next === current) return { snapshot, status: 'current', head: next }
  try {
    const saved = await api('/state', 'PUT', { revision: snapshot.revision, data })
    if (
      saved.revision !== snapshot.revision + 1 ||
      parseState(saved.data, available) !== canonical
    )
      throw Error('Сервер не подтвердил новую очередь. Обновите облако.')
    return { snapshot: saved, status: 'sent', head: next }
  } catch (error) {
    // Never auto-replay a stale write after another listener has taken over.
    if (error.code !== 'conflict') throw error
    const latest = await api('/state')
    if (!Number.isSafeInteger(latest.revision) || latest.revision <= snapshot.revision) throw error
    parseState(latest.data, available)
    return { snapshot: latest, status: 'changed' }
  }
}
