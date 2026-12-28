// All surfaces work in media seconds. LRC's positive offset advances the
// display, while a positive user correction delays this particular source.
export const maxLyricBytes = 1024 * 1024
export const maxLyricRows = 8192
const maxWordTags = 32768
const maxSeconds = 604800
const millis = (time) => Math.round(time * 1000)
const seconds = (value) => millis(value) / 1000
const pad = (n) => String(n).padStart(2, '0')
const encoder = new TextEncoder()
const tag = /^\[(\d{1,5}:[0-5]?\d(?:[.,]\d{1,6})?)\]/
const intro =
  /^\[(?:intro|verse|pre[- ]?chorus|chorus|hook|bridge|break(?:down)?|instrumental|interlude|refrain|outro|solo|drop|part|вступление|интро|куплет|предприпев|припев|бридж|проигрыш|переход|постприпев|соло|финал|аутро|часть)(?:[\s:.,#–—-][^\]]*)?\]$/iu
const info = /^\[(?:ti|ar|al|au|by|re|ve|la|length|language|tool|id):[^\]]*\]$/i
const displacement = /^\[offset:\s*([+-]?\d{1,8})\s*\]$/i
const broken = /^\[(?:\d+:|offset:)/i

export function clockValue(input) {
  if (typeof input !== 'string') return null
  const match = input.trim().match(/^(?:(\d{1,3}):)?(\d{1,5}):([0-5]?\d(?:[.,]\d{1,6})?)$/)
  if (!match || (match[1] && +match[2] >= 60)) return null
  const t = Number(match[1] || 0) * 3600 + Number(match[2]) * 60 + Number(match[3].replace(',', '.'))
  return t <= maxSeconds ? seconds(t) : null
}

export function lrcTime(t) {
  const ms = millis(Number.isFinite(t) ? Math.max(0, t) : 0)
  return (
    pad(Math.floor(ms / 60000)) +
    ':' +
    pad(Math.floor(ms / 1000) % 60) +
    '.' +
    String(ms % 1000).padStart(3, '0')
  )
}

export function lyricBytes(text) {
  return typeof text === 'string'
    ? text.length > maxLyricBytes
      ? text.length
      : encoder.encode(text).length
    : 0
}

export function readLyricBytes(buffer) {
  const bytes = new Uint8Array(buffer)
  if (bytes.length > maxLyricBytes) throw new Error('size')
  const encoding =
    bytes[0] === 255 && bytes[1] === 254
      ? 'utf-16le'
      : bytes[0] === 254 && bytes[1] === 255
        ? 'utf-16be'
        : 'utf-8'
  let text
  try {
    text = new TextDecoder(encoding, { fatal: true }).decode(bytes)
  } catch {
    throw new Error('encoding')
  }
  if (/[\u0000-\u0008\u000b\u000c\u000e-\u001f]/u.test(text)) throw new Error('encoding')
  if (!text.trim()) throw new Error('empty')
  return text.replace(/\r\n?/g, '\n')
}

function prefixes(line) {
  let text = line
  const times = []
  while (times.length <= 64) {
    const matched = tag.exec(text)
    if (!matched) break
    const time = clockValue(matched[1])
    if (time === null) break
    times.push(time)
    text = text.slice(matched[0].length).trimStart()
  }
  return { text, times }
}

export function editableLine(raw) {
  const line = raw.trim()
  if (!line || info.test(line) || displacement.test(line)) return null
  const parsed = prefixes(line)
  if (!parsed.text || intro.test(parsed.text)) return null
  return parsed
}

function wordParts(value) {
  const parts = []
  let from = 0,
    time
  for (const match of value.matchAll(/<(\d{1,5}:[0-5]?\d(?:[.,]\d{1,6})?)>/g)) {
    const next = clockValue(match[1])
    if (next === null) continue
    const text = value.slice(from, match.index)
    if (text || time != null) parts.push({ time, text })
    from = match.index + match[0].length
    time = next
  }
  if (time == null) return []
  parts.push({ time, text: value.slice(from) })
  return parts
}

const emptyDoc = (code) => ({
  rows: [],
  timed: [],
  sections: [],
  issues: code ? [{ code, line: 1 }] : [],
  offset: 0,
  wordCount: 0,
  length: 0,
  limited: !!code,
})

export function lyricDocument(text, { duration = 0, shift = 0, scale = 1 } = {}) {
  if (typeof text !== 'string' || !text) return emptyDoc()
  if (lyricBytes(text) > maxLyricBytes) return emptyDoc('size')
  const source = text.replace(/^\uFEFF/, '').split(/\r\n?|\n/, maxLyricRows + 1)
  if (source.length > maxLyricRows) return emptyDoc('size')
  const doc = emptyDoc()
  let expanded = 0
  let previous = -1
  const issue = (line, code) => {
    if (doc.issues.length < 50) doc.issues.push({ line, code })
  }
  for (const raw of source) {
    const offset = displacement.exec(raw.trim())
    const length = /^\[length:([^\]]+)\]$/i.exec(raw.trim())
    if (offset) doc.offset = Number(offset[1])
    if (length) doc.length = clockValue(length[1]) || 0
  }
  const factor = Number.isFinite(scale) && scale > 0 ? scale : 1
  const correction = Number.isFinite(shift) ? shift : 0
  function adjust(time, line) {
    const t = seconds((time - doc.offset / 1000) * factor + correction / 1000)
    if (t < 0) issue(line, 'early')
    if (t > maxSeconds || (duration > 0 && t > duration + 0.001)) issue(line, 'late')
    return Math.max(0, t)
  }
  for (const [i, raw] of source.entries()) {
    if (raw.length > 65536 || doc.rows.length >= maxLyricRows) return emptyDoc('size')
    const line = i + 1,
      value = raw.trim()
    if (info.test(value) || displacement.test(value)) continue
    const { text: body, times } = prefixes(value)
    if (times.length > 64) return emptyDoc('size')
    if (broken.test(body)) issue(line, 'invalid')
    const section = intro.test(body)
    if (!times.length) {
      if (value) doc.rows.push({ text: raw, line, section })
      continue
    }
    const parts = wordParts(body)
    const content = parts.length ? parts.map((p) => p.text).join('') : body
    if (/<\d+:/.test(content)) issue(line, 'invalid')
    if (times[0] < previous) issue(line, 'order')
    previous = times[0]
    expanded += times.length * body.length
    doc.wordCount += parts.length * times.length
    if (
      expanded > 2 * maxLyricBytes ||
      doc.rows.length + times.length > maxLyricRows ||
      doc.wordCount > maxWordTags
    )
      return emptyDoc('size')
    for (const time of times) {
      const row = { text: content, time: adjust(time, line), line, section }
      if (parts.length) {
        let last = time
        row.words = parts.map((part) => {
          const start = part.time == null ? time : part.time + time - times[0]
          if (start + 0.0001 < last) issue(line, 'wordOrder')
          last = start
          return { time: adjust(start, line), text: part.text }
        })
      }
      doc.rows.push(row)
    }
  }

  // Keep plain lines adjacent to their surrounding text. Sections preceding
  // a timestamp travel with the next verse when a repeated chorus is expanded.
  let anchor = -1
  const order = new Map()
  for (const row of doc.rows) {
    if (row.time != null) anchor = row.time
    order.set(row, anchor)
  }
  let next
  for (let i = doc.rows.length - 1; i >= 0; i--) {
    const row = doc.rows[i]
    if (row.section) {
      if (row.time == null && next != null) order.set(row, next)
      row.jump = row.time ?? next
    } else if (row.time != null) next = row.time
  }
  doc.rows.sort((a, b) => order.get(a) - order.get(b))
  for (const [index, row] of doc.rows.entries()) {
    if (row.section) doc.sections.push({ ...row, index })
    else if (row.time != null) {
      const before = doc.timed.at(-1)
      if (before?.words?.at(-1).time > row.time) issue(before.line, 'overlap')
      doc.timed.push({ ...row, index })
    }
  }
  return doc
}

export const parseLyrics = (text) => lyricDocument(text).rows

function atOrBefore(items, t) {
  let left = 0,
    right = items.length
  while (left < right) {
    const mid = Math.floor((left + right) / 2)
    if (items[mid].time <= t) left = mid + 1
    else right = mid
  }
  return left - 1
}

// Return the next change too, so word-level playback does not need a frame loop.
export function lyricMoment(doc, position) {
  const time = Number.isFinite(position) ? Math.max(0, position) : 0
  const i = atOrBefore(doc.timed, time)
  const row = doc.timed[i]
  const next = doc.timed[i + 1]?.time ?? Infinity
  const word = row?.words ? atOrBefore(row.words, time) : -1
  const end = row?.words?.at(-1)
  const gap = row ? (end && !end.text ? end.time : row.time + 4) : 0
  const hasGap = Number.isFinite(next) && next - gap >= 3
  const count = hasGap && time >= gap ? Math.ceil(next - time) : 0
  const update = Math.min(
    next,
    row?.words?.[word + 1]?.time ?? Infinity,
    count > 0 ? next - count + 1 : hasGap && time < gap ? gap : Infinity,
  )
  return { row, index: row?.index ?? -1, word, count, update }
}

export function serializeLyrics(doc, enhanced = true) {
  return doc.rows
    .map((row) => {
      if (row.time == null) return row.text
      const words =
        enhanced && row.words
          ? row.words.map((part) => '<' + lrcTime(part.time) + '>' + part.text).join('')
          : row.text
      return '[' + lrcTime(row.time) + ']' + words
    })
    .join('\n')
}

export function decodeChapters(text, duration = 0) {
  if (typeof text !== 'string') return []
  const result = []
  const seen = new Set()
  for (const line of text.slice(0, 65536).split(/\r?\n/)) {
    const pair = line
      .trim()
      .match(
        /^(?:[-•*]\s*)?\[?(\d{1,5}:\d{1,2}(?::\d{2})?(?:[.,]\d{1,3})?)\]?(?:\s+[-–—:·]?\s*|[-–—:·]\s*)(.+)$/u,
      )
    if (!pair) continue
    const time = clockValue(pair[1])
    const title = pair[2].trim().slice(0, 180)
    if (time == null || !title || seen.has(time) || (duration > 0 && time >= duration)) continue
    seen.add(time)
    result.push({ time, title })
    if (result.length >= 512) break
  }
  return result.sort((a, b) => a.time - b.time)
}

export function trackChapters(track, custom, duration) {
  if (typeof custom === 'string') return decodeChapters(custom, duration)
  const embedded = Array.isArray(track?.chapters)
    ? track.chapters
        .map((row) => {
          const time = row?.time ?? row?.startTime ?? row?.start
          return Number.isFinite(time) && time >= 0 ? lrcTime(time) + ' ' + (row?.title || '') : ''
        })
        .join('\n')
    : track?.chapters
  return decodeChapters(
    [embedded, track?.description, track?.comment, track?.tags?.chapters]
      .filter((s) => typeof s === 'string')
      .join('\n'),
    duration,
  )
}
