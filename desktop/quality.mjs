export function formatLabel(format) {
  const { sampleRate: rate, bitsPerSample: bits, lossless, codec, container } = format || {}
  const name = container === 'WAVE' ? 'WAV' : codec || container
  if (!name) return ''
  const hiRes = lossless && bits >= 24 && rate > 48000
  return [
    name.toUpperCase(),
    hiRes ? 'Hi-Res' : lossless ? 'Lossless' : '',
    bits && bits + ' бит',
    rate && (rate / 1000).toLocaleString('ru') + ' кГц',
  ]
    .filter(Boolean)
    .join(' · ')
}
export async function bestAudio(client, id) {
  const result = await client.tracksFileInfo(id, { quality: 'lossless', transport: 'raw' })
  const info = result?.downloadInfo
  if (!info || info.transport !== 'raw' || info.isEncrypted) return null
  const url = [...(info.urls || []), info.url].find((u) => u?.startsWith('https://'))
  if (!url) return null
  if (info.isLossless) return { url, tag: 'FLAC · Lossless' }
  if (['aac-mp4', 'aac', 'mp3', 'he-aac-mp4', 'he-aac'].includes(info.codec) && info.bitrate > 0) {
    const codec = info.codec.replace('-mp4', '').toUpperCase()
    return { url, tag: codec + ' · ' + info.bitrate + ' кбит/с' }
  }
  return null
}

// Read only STREAMINFO from native FLAC or its ISO-BMFF dfLa box. Never buffer the whole track.
export function flacFormat(bytes) {
  let off
  if (bytes.toString('ascii', 0, 4) === 'fLaC') off = 4
  else {
    if (bytes.toString('ascii', 4, 8) !== 'ftyp') return
    const box = bytes.indexOf('dfLa', 8, 'ascii')
    if (box < 0) return
    off = box + 8
  }
  if (bytes.length < off + 38 || (bytes[off] & 127) !== 0 || bytes.readUIntBE(off + 1, 3) !== 34) return
  const fields = bytes.readUInt32BE(off + 14)
  const sampleRate = fields >>> 12,
    bitsPerSample = ((fields >>> 4) & 31) + 1
  if (sampleRate < 8000 || sampleRate > 768000 || bitsPerSample < 8) return
  return formatLabel({ codec: 'FLAC', lossless: true, bitsPerSample, sampleRate })
}

export function inspectFlac(body, onFormat) {
  let header = Buffer.alloc(0)
  return body.pipeThrough(
    new TransformStream({
      transform(chunk, controller) {
        if (header) {
          header = Buffer.concat([header, chunk.subarray(0, 65536 - header.length)])
          const label = flacFormat(header)
          if (label) onFormat(label)
          if (label || header.length === 65536) header = null
        }
        controller.enqueue(chunk)
      },
    }),
  )
}
