import { materialTone } from './appearance.mjs'

const MiB = 1024 * 1024
const pictures = ['image/png', 'image/jpeg', 'image/webp']
const movies = ['video/mp4', 'video/webm']
const database = 'noctlume-appearance'
const store = 'materials'

export async function inspectMedia(blob) {
  const movie = movies.includes(blob?.type)
  if ((!movie && !pictures.includes(blob?.type)) || !blob.size || blob.size > (movie ? 64 : 16) * MiB)
    throw Error('unsupported')
  const bytes = new Uint8Array(await blob.slice(0, 16).arrayBuffer())
  const tag = (offset, ...expected) => expected.every((value, i) => bytes[offset + i] === value)
  const ascii = (offset, value) => tag(offset, ...[...value].map((c) => c.charCodeAt(0)))
  const format = {
    'image/png': tag(0, 137, 80, 78, 71, 13, 10, 26, 10),
    'image/jpeg': tag(0, 255, 216, 255),
    'image/webp': ascii(0, 'RIFF') && ascii(8, 'WEBP'),
    'video/mp4': ascii(4, 'ftyp'),
    'video/webm': tag(0, 26, 69, 223, 163),
  }
  if (!format[blob.type]) throw Error('unsupported')
  return movie
}

// Keep a single blob per SQLite profile. Blob.slice drops a selected File's
// name and modification time. The material is never part of a portable JSON.
export function materialStore(owner, value, marker) {
  if (!owner || typeof owner !== 'string' || owner.length > 200) return Promise.reject(Error('storage'))
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(database, 1)
    const failed = () => reject(Error('storage'))
    request.onerror = failed
    request.onupgradeneeded = () => request.result.createObjectStore(store)
    request.onsuccess = () => {
      const db = request.result
      try {
        const tx = db.transaction(store, value === undefined ? 'readonly' : 'readwrite')
        const rows = tx.objectStore(store)
        const action = value ? rows.put(value, owner) : rows.get(owner)
        if (value === null) {
          action.onsuccess = () => {
            if (marker && action.result?.marker === marker) rows.delete(owner)
          }
        }
        tx.oncomplete = () => resolve(value === undefined ? action.result : value)
        tx.onabort = failed
      } catch {
        failed()
      } finally {
        db.close()
      }
    }
  })
}

export async function prepareMaterial(file, signal) {
  const video = await inspectMedia(file)
  signal.throwIfAborted()
  const blob = file.slice(0, file.size, file.type)
  const media = video ? document.createElement('video') : new Image()
  const url = URL.createObjectURL(blob)
  if (video) {
    media.preload = 'auto'
    media.defaultMuted = media.muted = true
    media.volume = 0
    media.playsInline = true
  }
  let timeout, cancel
  try {
    await new Promise((resolve, reject) => {
      const fail = () => reject(Error('unsupported'))
      cancel = () => reject(signal.reason)
      signal.addEventListener('abort', cancel, { once: true })
      timeout = setTimeout(fail, 15000)
      media.onerror = fail
      media[video ? 'onloadeddata' : 'onload'] = resolve
      media.src = url
    })
    signal.throwIfAborted()
    const width = video ? media.videoWidth : media.naturalWidth
    const height = video ? media.videoHeight : media.naturalHeight
    if (!width || !height || width * height > 33554432) throw Error('unsupported')
    const preview = document.createElement('canvas')
    preview.width = preview.height = 16
    const context = preview.getContext('2d')
    context.drawImage(media, 0, 0, 16, 16)
    const pixels = Array.from(context.getImageData(0, 0, 16, 16).data)
    if (video) return { blob, video, pixels }
    // Flatten animated PNG/WebP and strip location/EXIF. The local file
    // itself stays unchanged and no file system path reaches the app.
    const ratio = Math.min(1, 3840 / Math.max(width, height))
    preview.width = Math.max(1, Math.round(width * ratio))
    preview.height = Math.max(1, Math.round(height * ratio))
    context.drawImage(media, 0, 0, preview.width, preview.height)
    const still = await new Promise((resolve) => preview.toBlob(resolve, 'image/webp', 0.94))
    signal.throwIfAborted()
    if (!still?.size || still.size > 16 * MiB) throw Error('unsupported')
    return { blob: still, video, pixels }
  } finally {
    clearTimeout(timeout)
    signal.removeEventListener('abort', cancel)
    media.onerror = media.onload = media.onloadeddata = null
    media.removeAttribute('src')
    if (video) media.load()
    URL.revokeObjectURL(url)
  }
}

export async function readMaterial(owner, marker) {
  const material = await materialStore(owner)
  if (
    !material ||
    !marker ||
    material.marker !== marker ||
    (await inspectMedia(material.blob)) !== material.video ||
    !Array.isArray(material.pixels) ||
    material.pixels.length !== 1024 ||
    material.pixels.some((n) => !Number.isInteger(n) || n < 0 || n > 255)
  )
    throw Error('missing')
  return material
}

export function materialCaption(material, frost) {
  const { shade: tone, ink } = materialTone(material.pixels, frost)
  return {
    color: ink,
    background: 'rgb(' + tone + ' ' + tone + ' ' + tone + ')',
  }
}
