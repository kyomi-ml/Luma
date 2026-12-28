import { audioMeter } from './audioMeasure.mjs'

const maxBlock = 1024 * 1024
const four = (bytes, i) => String.fromCharCode(bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3])
const pcmGuid = [1, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113]

export async function fetchSlice(url, from, size, request = fetch) {
  if (!Number.isSafeInteger(from) || from < 0 || !Number.isSafeInteger(size) || size < 1 || size > maxBlock)
    throw Error('range')
  const response = await request(url, {
    headers: { Range: 'bytes=' + from + '-' + (from + size - 1) },
    signal: AbortSignal.timeout(15000),
    credentials: 'omit',
    redirect: 'error',
    cache: 'no-store',
  })
  const length = Number(response.headers.get('content-length'))
  // Cross-origin WebView requests do not necessarily expose Content-Range.
  const range = response.headers.get('content-range')
  if (response.status !== 206 || !Number.isSafeInteger(length) || length < 1 || length > size ||
      (range && !range.startsWith('bytes ' + from + '-' + (from + length - 1) + '/'))) {
    await response.body?.cancel()
    throw Error('range')
  }
  const bytes = new Uint8Array(await response.arrayBuffer())
  if (bytes.length !== length) throw Error('truncated')
  return bytes
}

// Accept plain integer PCM and WAVE_FORMAT_EXTENSIBLE with PCM subformat.
// Skip large metadata chunks by offset. No scan for magic bytes inside audio.
export async function waveFormat(read) {
  let bytes = await read(0, 65536)
  if (four(bytes, 0) !== 'RIFF' || four(bytes, 8) !== 'WAVE') return null
  let view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  const total = view.getUint32(4, true) + 8
  let format, base = 0, offset = 12
  for (let count = 0; count < 128 && offset + 8 <= total; count++) {
    if (offset - base + Math.min(48, total - offset) > bytes.length) {
      bytes = await read(offset, Math.min(65536, total - offset))
      base = offset
      view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
    }
    const i = offset - base
    if (i + 8 > bytes.length) throw Error('truncated')
    const tag = four(bytes, i)
    const size = view.getUint32(i + 4, true)
    const body = i + 8
    if (offset + 8 + size > total) throw Error('truncated')
    if (tag === 'fmt ') {
      if (format || size < 16 || body + 16 > bytes.length) return null
      const type = view.getUint16(body, true)
      if (type !== 1 && (type !== 0xfffe || size < 40 || view.getUint16(body + 16, true) < 22 ||
          !pcmGuid.every((v, j) => bytes[body + 24 + j] === v))) return null
      const channels = view.getUint16(body + 2, true)
      const rate = view.getUint32(body + 4, true)
      const frame = view.getUint16(body + 12, true)
      const bits = view.getUint16(body + 14, true)
      if (![16, 24, 32].includes(bits) || ![1, 2].includes(channels) || rate < 8000 || rate > 192000 ||
          frame !== channels * bits / 8 || view.getUint32(body + 8, true) !== frame * rate) return null
      format = { channels, rate, frame, bits }
    } else if (tag === 'data') {
      if (!format || !size || size % format.frame || size > format.frame * format.rate * 86400) return null
      return { ...format, start: offset + 8, size }
    }
    offset += 8 + size + size % 2
  }
  return null
}

export function decodeWaveBlock(bytes, { bits, frame }, buffers) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  const width = bits / 8
  const scale = 2 ** (bits - 1)
  for (let channel = 0; channel < buffers.length; channel++) {
    const out = buffers[channel]
    for (let i = channel * width, k = 0; i < bytes.length; i += frame, k++) {
      const value = width === 2 ? view.getInt16(i, true) : width === 4 ? view.getInt32(i, true) :
        (bytes[i] | bytes[i + 1] << 8 | (bytes[i + 2] << 24) >> 8)
      out[k] = value / scale
    }
  }
}

export async function analyseWave(read, progress = () => {}) {
  const format = await waveFormat(read)
  if (!format) return null
  const { channels, rate, frame, start, size } = format
  const meter = audioMeter(rate, channels)
  const frames = Math.min(Math.floor(maxBlock / frame), size / frame)
  const buffers = Array.from({ length: channels }, () => new Float32Array(frames))
  let reported = -1
  for (let offset = 0; offset < size;) {
    const n = Math.min(frames * frame, size - offset)
    const bytes = await read(start + offset, n)
    if (bytes.length !== n) throw Error('truncated')
    decodeWaveBlock(bytes, format, buffers)
    meter.push(buffers.map((v) => v.subarray(0, n / frame)))
    offset += n
    const percent = Math.floor(offset * 100 / size)
    if (percent !== reported) progress(percent)
    reported = percent
  }
  return meter.finish()
}
