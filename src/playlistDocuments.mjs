import { cleanPlaylistLabel, MAX_BYTES, MAX_ROWS } from './playlistImport.mjs'

const label = (value) => {
  const clean = cleanPlaylistLabel(value)
  if (/[\\/]|(?:^|\s)[a-z]+:\/|\b(?:[a-f0-9]{32,}|[a-f\d]{8}-(?:[a-f\d]{4}-){3}[a-f\d]{12})\b/i.test(clean))
    return ''
  return clean
}

function metadata(track, sanitize = label) {
  const title = sanitize(track?.title)
  const version = sanitize(track?.version)
  if (!title || (track?.version && !version)) return null
  const named = [version, '(' + version + ')', '[' + version + ']'].some((part) =>
    title.toLowerCase().endsWith(' ' + part.toLowerCase()),
  )
  const suffix = version && !named ? ' (' + version + ')' : ''
  if (title.length + suffix.length > 512) return null
  // A slash is also a path separator. Permit only this unambiguous artist
  // credit, never a path suffix in a title, an album or a directory name.
  const credit = cleanPlaylistLabel(track.artist)
  const artist = /^AC\/DC$/i.test(credit) ? credit : sanitize(track.artist)
  const record = { title: title + suffix, artist, album: sanitize(track.album) }
  if (Number.isFinite(track.seconds) && track.seconds > 0) record.duration = track.seconds
  if (typeof track.explicit === 'boolean') record.explicit = track.explicit
  if (typeof track.live === 'boolean') record.live = track.live
  return record
}

function csvCell(value) {
  let text = String(value ?? '')
  // Quoting alone does not disable spreadsheet formulas.
  if (/^[=+\-@]/.test(text.normalize('NFKC').trimStart())) text = "'" + text
  return '"' + text.replaceAll('"', '""') + '"'
}

function fail(code) {
  throw Object.assign(new Error(code), { code })
}

export function portableDocument(list, format) {
  if (!['playlist-json', 'playlist-csv'].includes(format)) fail('IMPORT_UNSUPPORTED')
  if (list.tracks.length > MAX_ROWS) fail('IMPORT_TOO_MANY_ROWS')
  const csv = format === 'playlist-csv'
  const editions = csv && list.tracks.some((t) => typeof t?.explicit === 'boolean' || typeof t?.live === 'boolean')
  const title = label(list.title) || 'playlist'
  const parts = []
  const sample = []
  const encoder = new TextEncoder()
  let bytes = 0
  let count = 0
  const write = (value) => {
    bytes += encoder.encode(value).byteLength
    if (bytes > MAX_BYTES) fail('IMPORT_TOO_LARGE')
    parts.push(value)
  }
  write(
    csv
      ? '\uFEFFPlaylist,Title,Artist,Album,Duration' + (editions ? ',Explicit,Live' : '') + '\r\n'
      : '{"title":' + JSON.stringify(title) + ',"tracks":[',
  )
  for (const track of list.tracks) {
    const row = metadata(track)
    if (!row) continue
    if (sample.length < 3) sample.push(row)
    if (csv) {
      const cells = [title, row.title, row.artist, row.album, row.duration]
      if (editions) cells.push(row.explicit, row.live)
      write(cells.map(csvCell).join(',') + '\r\n')
    } else write((count ? ',' : '') + JSON.stringify(row))
    count++
  }
  if (!count) fail('EXPORT_EMPTY')
  if (!csv) write(']}')
  return { text: parts.join(''), count, sample, bytes }
}

export function publicPlaylist(list) {
  if (!Array.isArray(list?.tracks)) fail('LINK_UNAVAILABLE')
  if (list.tracks.length > MAX_ROWS) fail('IMPORT_TOO_MANY_ROWS')
  const rows = []
  list.tracks.forEach((track, i) => {
    // A provider display name can legitimately contain a slash. Portable
    // exports and network search still reject ambiguous relative paths.
    const row = metadata(track, cleanPlaylistLabel)
    if (row) rows.push({ ...row, position: i })
  })
  if (!rows.length) fail('LINK_UNAVAILABLE')
  const total = Number.isSafeInteger(list.count) ? Math.max(list.count, list.tracks.length) : list.tracks.length
  return { title: label(list.title), rows, skipped: total - rows.length }
}
