import { inspectMedia } from './backgroundMedia.mjs'

// A legacy entry is a flattened WebP or the original muted MP4/WebM. The
// native host validates the current profile, header and payload independently.
const packet = 192 * 1024
const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/

export function encode(bytes) {
  if (typeof bytes.toBase64 === 'function') return bytes.toBase64()
  let binary = ''
  for (let i = 0; i < bytes.length; i += 16384)
    binary += String.fromCharCode(...bytes.subarray(i, i + 16384))
  return btoa(binary)
}

// Called only after the saved background has rendered in the classic player.
// The command needs the profile number and marker, never a path or filename.
export async function transferBackground(media, call, signal) {
  const { epoch, marker, blob, video } = media
  const owner = Number(media.owner)
  if (
    !Number.isSafeInteger(owner) || owner <= 0 ||
    !Number.isSafeInteger(epoch) || epoch <= 0 ||
    typeof marker !== 'string' || !uuid.test(marker) ||
    !(blob instanceof Blob) || blob.size < 16 ||
    !['image/webp', 'video/mp4', 'video/webm'].includes(blob.type)
  ) return false
  signal.throwIfAborted()
  if ((await inspectMedia(blob)) !== video) return false
  signal.throwIfAborted()
  const send = (payload) => call('migrateBackground', payload)
  const ticket = await send({ op: 'begin', epoch, owner, marker, mime: blob.type, size: blob.size })
  if (typeof ticket !== 'string' || !uuid.test(ticket)) return false
  let complete = false
  try {
    for (let offset = 0; offset < blob.size; offset += packet) {
      signal.throwIfAborted()
      const end = Math.min(blob.size, offset + packet)
      const bytes = new Uint8Array(await blob.slice(offset, end).arrayBuffer())
      signal.throwIfAborted()
      const accepted = await send({ op: 'chunk', ticket, offset, data: encode(bytes) })
      if (accepted !== end) return false
    }
    signal.throwIfAborted()
    complete = (await send({ op: 'finish', ticket })) === true
    return complete
  } finally {
    if (!complete) await send({ op: 'cancel', ticket }).catch(() => {})
  }
}
