import { mediaText } from './mediaState.mjs'

// Keep reports local. Only the file the listener explicitly saves leaves
// the journal. A receipt belongs to one launch and one chosen format.
const bits = new Map([
  ['lastfm', 1],
  ['listenbrainz', 2],
])
const batchSize = 1000
export function reportPeriod(now = Date.now()) {
  return { from: Math.max(0, now - 14 * 86400000), to: now, events: true }
}

export function listenReport(kind, journal, summary, period) {
  const mask = bits.get(kind)
  if (!mask || !Array.isArray(summary?.events) || !Array.isArray(journal)) throw Error('report')
  const events = new Map()
  for (const event of summary.events) {
    if (
      !event ||
      typeof event.id !== 'string' ||
      !/^[a-zA-Z0-9_-]{1,64}$/.test(event.id) ||
      !Number.isSafeInteger(event.ms) ||
      !Number.isSafeInteger(event.at) ||
      event.at < period.from ||
      event.at >= period.to
    )
      continue
    // The host aggregates all intervals for one play, including seek/pause.
    // Duplicate aggregate responses must not be added together.
    events.set(event.id, event)
  }
  const rows = []
  for (const row of journal) {
    const event = events.get(row?.eventId)
    if (!event) continue
    events.delete(row.eventId)
    if (
      row.failed ||
      row.private ||
      row.titleFromFile ||
      row.exported & mask ||
      !Number.isSafeInteger(row.at) ||
      Math.abs(row.at - event.at) > 5000 ||
      !Number.isFinite(row.seconds) ||
      row.seconds <= 30 ||
      row.seconds > 86400 ||
      event.ms < Math.min(row.seconds * 500, 240000)
    )
      continue
    rows.push({ row, event })
  }
  // Only normalize the batch the user can actually preview and save.
  rows.sort((a, b) => a.event.at - b.event.at)
  const items = []
  for (const { row, event } of rows) {
    const title = mediaText(row.title)
    const artist = mediaText(row.artist)
    if (!title || !artist) continue
    // A quoted formula still runs in many spreadsheet readers.
    if (kind === 'lastfm' && (/^[+\-=@]/.test(title) || /^[+\-=@]/.test(artist))) continue
    items.push({
      id: event.id,
      title,
      artist,
      at: Math.floor(event.at / 1000),
      duration: Math.round(row.seconds * 1000),
    })
    if (items.length > batchSize) break
  }
  return { kind, items: items.slice(0, batchSize), more: items.length > batchSize || !!summary.limited }
}

export function reportDocument({ kind, items }) {
  if (!bits.has(kind) || !items?.length || items.length > batchSize) throw Error('report')
  if (kind === 'lastfm') {
    const csv = (s) => '"' + s.replaceAll('"', '""') + '"'
    return (
      'artist,track,timestamp,duration\r\n' +
      items
        .map((item) =>
          [csv(item.artist), csv(item.title), item.at, Math.round(item.duration / 1000)].join(','),
        )
        .join('\r\n') +
      '\r\n'
    )
  }
  return JSON.stringify({
    listen_type: 'import',
    payload: items.map((item) => ({
      listened_at: item.at,
      track_metadata: {
        artist_name: item.artist,
        track_name: item.title,
        additional_info: { duration_ms: item.duration, media_player: 'noctlume' },
      },
    })),
  })
}

export function receipt(journal, { kind, items }) {
  const mask = bits.get(kind)
  if (!mask || !items?.length) return journal
  const ids = new Set(items.map((item) => item.id))
  return journal.map((row) => (ids.has(row.eventId) ? { ...row, exported: row.exported | mask } : row))
}
