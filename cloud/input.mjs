// Wire types are deliberately separate from local profile values, which contain absolute paths.
export class Problem extends Error {
  constructor(status, code, message) {
    super(message)
    this.status = status
    this.code = code
  }
}
export function check(value, status = 400, code = 'invalid', message = 'Проверьте данные запроса.') {
  if (!value) throw new Problem(status, code, message)
}

export const MiB = 1024 * 1024
export const CHUNK = 4 * MiB
export const MAX_STATE = 64 * MiB
export const DIGEST = /^[a-f0-9]{64}$/
export const ACCOUNT = /^\d{1,32}$/
export const SESSION = /^[\w-]{43}$/
export const DEVICE = /^[0-9a-f]{32}$/
export function text(value, max = 512, required = false) {
  check(typeof value === 'string' && value.length <= max && !/[\u0000-\u001f\u007f]/u.test(value))
  if (required) check(value.trim().length)
  return value
}
export function fields(obj, allowed) {
  check(obj && typeof obj === 'object' && !Array.isArray(obj))
  check(
    Object.keys(obj).every((k) => allowed.includes(k)),
    400,
    'schema',
    'В запросе есть неподдерживаемые поля.',
  )
}
function key(value) {
  check(!/[/\\]/u.test(text(value, 192, true)))
  return value
}
function duration(value) {
  check(Number.isFinite(value) && value >= 0 && value <= 604800)
  return value
}

export function parseState(data, ready) {
  fields(data, ['playlists', 'queue', 'position', 'time'])
  let count = 0
  function tracks(rows) {
    check(Array.isArray(rows))
    count += rows.length
    check(count <= 300000, 413, 'too_many_tracks', 'В очереди и плейлистах больше 300 000 записей.')
    return rows.map((t) => {
      fields(t, ['id', 'artist', 'title', 'seconds', 'fileId'])
      const track = {
        id: key(t.id),
        title: text(t.title),
        artist: text(t.artist ?? ''),
        seconds: duration(t.seconds ?? 0),
      }
      if (t.fileId != null) {
        check(typeof t.fileId === 'string' && DIGEST.test(t.fileId))
        check(ready.has(t.fileId), 409, 'file_missing', 'Сначала загрузите все личные файлы этой подборки.')
        track.fileId = t.fileId
      }
      return track
    })
  }
  check(Array.isArray(data.playlists) && data.playlists.length <= 1000)
  const ids = new Set()
  const playlists = data.playlists.map((p) => {
    fields(p, ['id', 'title', 'tracks'])
    check(!ids.has(p.id))
    ids.add(p.id)
    return { id: key(p.id), title: text(p.title, 512, true), tracks: tracks(p.tracks) }
  })
  const queue = tracks(data.queue)
  const position = data.position ?? 0
  check(Number.isSafeInteger(position) && position >= 0 && position < Math.max(1, queue.length))
  const result = JSON.stringify({ playlists, queue, position, time: duration(data.time ?? 0) })
  check(Buffer.byteLength(result) <= MAX_STATE, 413, 'too_large', 'Превышен размер профиля.')
  return result
}
export function parseUpload(body) {
  fields(body, ['id', 'title', 'artist', 'size', 'type', 'seconds'])
  check(typeof body.id === 'string' && DIGEST.test(body.id))
  check(
    Number.isSafeInteger(body.size) && body.size > 0 && body.size <= 1024 * MiB,
    413,
    'file_size',
    'Файл должен быть от 1 байта до 1 ГиБ.',
  )
  check(
    !body.type || /^(audio\/[-+.\w]{1,60}|application\/(ogg|octet-stream))$/i.test(text(body.type, 100)),
    415,
    'type',
    'Ожидается аудиофайл.',
  )
  return {
    id: body.id,
    size: body.size,
    title: text(body.title, 512, true),
    artist: text(body.artist ?? ''),
    seconds: duration(body.seconds ?? 0),
  }
}
export function mediaType(buf) {
  const magic = buf.toString('latin1')
  if (magic.startsWith('RIFF') && magic.slice(8, 12) === 'WAVE') return 'audio/wav'
  if (magic.startsWith('fLaC')) return 'audio/flac'
  if (magic.startsWith('OggS')) return 'audio/ogg'
  if (magic.startsWith('ID3')) return 'audio/mpeg'
  if (magic.startsWith('\x1a\x45\xdf\xa3')) return 'audio/webm'
  if (magic.slice(4, 8) === 'ftyp') return 'audio/mp4'
  if (buf[0] === 255 && (buf[1] & 0xf6) === 0xf0) return 'audio/aac'
  if (buf[0] === 255 && (buf[1] & 0xe0) === 0xe0) return 'audio/mpeg'
  throw new Problem(415, 'type', 'Формат файла не поддерживается.')
}

export function byteRange(header, total) {
  if (header == null) return { start: 0, end: total - 1 }
  const parsed = /^bytes=(\d*)-(\d*)$/.exec(header)
  const invalidRange = () => new Problem(416, 'range', 'Неверный диапазон байтов.')
  if (!parsed || (!parsed[1] && !parsed[2])) throw invalidRange()
  const [, a, b] = parsed
  const start = a ? Number(a) : Math.max(0, total - Number(b))
  const end = a && b ? Math.min(total - 1, Number(b)) : total - 1
  if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end) || start >= total || start > end)
    throw invalidRange()
  return { start, end }
}
