// File contents stay inside the import worker. Only whitelisted metadata leaves it.
import { xmlPlaylists } from './playlistXml.mjs'

export const MAX_BYTES = 8 * 1024 * 1024
export const MAX_ROWS = 50_000

function fail(code) {
  throw Object.assign(new Error(code), { code })
}

function decode(input) {
  let text
  if (typeof input === 'string') {
    if (input.length > MAX_BYTES || new TextEncoder().encode(input).length > MAX_BYTES) fail('IMPORT_TOO_LARGE')
    text = input
  } else {
    const bytes = input instanceof ArrayBuffer ? new Uint8Array(input) : input
    if (!(bytes instanceof Uint8Array)) fail('IMPORT_INVALID')
    if (bytes.byteLength > MAX_BYTES) fail('IMPORT_TOO_LARGE')
    const encoding = bytes[0] === 255 && bytes[1] === 254 ? 'utf-16le'
      : bytes[0] === 254 && bytes[1] === 255 ? 'utf-16be' : 'utf-8'
    try {
      text = new TextDecoder(encoding, { fatal: true }).decode(bytes)
    } catch {
      fail('IMPORT_ENCODING')
    }
  }
  if (/[\u0000-\u0008\u000b\u000c\u000e-\u001f]/.test(text)) fail('IMPORT_ENCODING')
  if (!text.trim()) fail('IMPORT_EMPTY')
  return text.replace(/^\ufeff/, '')
}

// Do not treat paths, signed links or exported account fields as searchable metadata.
// Allow artist names such as AC/DC, but not drive letters, paths or filenames.
function label(value) {
  if (typeof value !== 'string' || value.length > 512) return ''
  const result = value.replace(/\s+/g, ' ').trim()
  const s = result.normalize('NFKC')
  if (/[\u0000-\u001f\u007f\u200b-\u200f\u202a-\u202e\u2066-\u2069\\]|%(?:25)*(?:2f|5c|3a)|\S@\S/i.test(s)) return ''
  if (/(?:^|\s)(?:\.{0,2}\/\S|[a-z]:\/)|\/[^/ ]+\/|\.(?:mp3|m4a|aac|ogg|opus|flac|wav|wma|aiff?|ape|mp4)(?:\s|$)/i.test(s)) return ''
  if (/:\/|(?:^|\s)(?:file|https?|ftp|spotify|youtube|soundcloud|data|blob|javascript):|(?:^|\s)(?:www\.|[\w.-]+\.[a-z]{2,}\/)/i.test(s)) return ''
  if (/(?:cookie|authorization|bearer|oauth|api[-_ ]?key|token|password|sessionid|signature|secret|пароль)\s*[:= ]|\w=\S|[a-z\d_-]{40,}/i.test(s)) return ''
  return result
}

export { label as cleanPlaylistLabel }

// Never retain arbitrary links, signed parameters, private share codes, or a full provider payload.
function publicRef(value, kind) {
  const s = typeof value === 'string' ? value.trim() : Number.isSafeInteger(value) ? String(value) : ''
  if (!s || s.length > 2048) return ''
  if (/^spotify:track:[A-Za-z0-9]{1,32}$/.test(s)) return s
  if (kind === 'video' && /^[\w-]{1,24}$/.test(s)) return 'youtube:' + s
  if (kind === 'id' && /^[\w-]{1,32}$/.test(s)) return s
  if (!/^https?:\/\//i.test(s)) return ''
  let url
  try { url = new URL(s) } catch { return '' }
  if (url.username || url.password || url.port) return ''
  const host = url.hostname.replace(/^www\./, '')
  const path = url.pathname.replace(/\/$/, '')
  if (['music.youtube.com', 'youtube.com', 'm.youtube.com', 'youtu.be'].includes(host)) {
    const id = path === '/watch' ? url.searchParams.get('v') : /^\/(?:shorts\/)?([\w-]+)$/.exec(path)?.[1]
    return /^[\w-]{11}$/.test(id || '') ? 'youtube:' + id : ''
  }
  if (host === 'music.apple.com' && /^\d+$/.test(url.searchParams.get('i') || '')) return 'apple:' + url.searchParams.get('i')
  if (
    (host === 'soundcloud.com' && /^\/[\w-]+\/(?!s-)[\w-]+$/.test(path)) ||
    (host === 'open.spotify.com' && /^\/(?:intl-\w+\/)?track\/[a-zA-Z0-9]{1,32}$/.test(path)) ||
    (/^music\.yandex\.(?:ru|com|by|kz)$/.test(host) && /^\/(?:album\/\d+\/)?track\/\d+$/.test(path)) ||
    (['deezer.com', 'tidal.com', 'listen.tidal.com'].includes(host) && /^\/(?:\w+\/)?track\/\d+$/.test(path)) ||
    (host === 'vk.com' && /^\/audio-?\d+_\d+$/.test(path))
  ) return 'https://' + host + path
  return ''
}

function splitName(value) {
  if (!label(value)) return { reference: publicRef(value) }
  const name = value.trim().replace(/^\d{1,4}[.)]\s+/, '')
  const dash = /\s[-–—]\s/.exec(name)
  return dash
    ? { artist: name.slice(0, dash.index).trim(), title: name.slice(dash.index + dash[0].length).trim() }
    : { artist: '', title: name }
}

function* lines(text) {
  for (const match of text.matchAll(/[^\r\n]+/g)) {
    const line = match[0].trim()
    if (line) yield line
  }
}

function* plain(text) {
  for (const line of lines(text)) {
    if (line.startsWith('#')) continue
    if (line.includes('\t')) yield null
    else if (/^(?:[\w-]{11}|[A-Za-z0-9]{22})$/.test(line) && /[0-9_-]/.test(line)) yield { reference: line }
    else yield splitName(line)
  }
}

function seconds(value, milliseconds = false) {
  if (typeof value !== 'number' && typeof value !== 'string') return
  const raw = String(value).trim().replace(',', '.')
  if (!/^(?:\d{1,3}:)?(?:\d{1,3}:)?\d{1,10}(?:\.\d{1,6})?$/.test(raw)) return
  const parts = raw.split(':').map(Number)
  if (parts.slice(1).some(n => n >= 60)) return
  let duration = parts.reduce((total, n) => total * 60 + n, 0)
  if (parts.length === 1 && (milliseconds || duration > 86400)) duration /= 1000
  if (duration > 0 && duration <= 86400) return duration
}

const normalizeKey = (key) => key.toLowerCase().replace(/[^a-zа-яё0-9]/g, '')
const headers = {
  playlist: 'playlist playlistname playlisttitle плейлист названиеплейлиста имяплейлиста',
  title: 'trackname tracktitle title song songname songtitle musicsongtitle videotitle track название названиетрека названиепесни названиекомпозиции названиевидео трек песня композиция заголовок',
  name: 'name имя',
  version: 'trackversion version версиятрека версия',
  explicit: 'explicit isexplicit explicitlyrics ненормативнаялексика',
  rating: 'contentwarning contentrating',
  clean: 'clean isclean',
  live: 'live islive концертнаяверсия',
  studio: 'studio студийнаяверсия',
  artist: 'artist artists artistname artistnames musicartistname trackartist performer author исполнитель исполнители исполнителии артист артисты автор авторы имяисполнителя',
  albumArtist: 'albumartist albumartists исполнительальбома артистальбома',
  album: 'album albumname albumtitle musicalbumtitle альбом названиеальбома',
  duration: 'duration time length durationsec durationseconds durations trackduration время длительность длительностьсек длительностьс продолжительность продолжительностьсек',
  ms: 'durationms trackdurationms lengthms totaltime durationmilliseconds длительностьмс продолжительностьмс времямс',
  link: 'uri url trackurl trackuri link tracklink ссылка ссылканатрек адрес permalinkurl spotifyuri',
  video: 'videoid youtubeid youtubevideoid идентификаторвидео idвидео',
  id: 'trackid songid spotifyid isrc idтрека идентификатортрека',
}

function columnMap(header) {
  const keys = header.map(normalizeKey)
  const columns = Object.create(null)
  for (const [field, aliases] of Object.entries(headers)) {
    for (const alias of aliases.split(' ')) {
      const col = keys.indexOf(alias)
      if (col >= 0) {
        columns[field] = col
        break
      }
    }
  }
  if (columns.title == null && columns.name != null && (columns.artist ?? columns.album ?? columns.albumArtist) != null)
    columns.title = columns.name
  return columns.title != null || columns.video != null || columns.link != null || columns.id != null ? columns : null
}

// Scan by record rather than splitting on newlines: quoted CSV fields can contain CR/LF.
function* records(text, sep) {
  let index = 0
  while (index < text.length) {
    const row = []
    for (;;) {
      if (row.length >= 512) fail('IMPORT_INVALID')
      let start = index
      if (text[index] === '"') {
        start = ++index
        for (;;) {
          index = text.indexOf('"', index)
          if (index < 0 || index - start > 65_536) fail('IMPORT_INVALID')
          if (text[index + 1] !== '"') break
          index += 2
        }
        row.push(text.slice(start, index++).replaceAll('""', '"'))
        while (text[index] === ' ') index++
      } else {
        while (index < text.length && text[index] !== sep && text[index] !== '\n' && text[index] !== '\r') index++
        if (index - start > 65_536) fail('IMPORT_INVALID')
        row.push(text.slice(start, index).trim())
      }
      const delimiter = text[index++]
      if (delimiter === '\r' || delimiter === '\n' || delimiter === undefined) break
      if (delimiter !== sep) fail('IMPORT_INVALID')
    }
    if (row.length > 1 || row[0]) yield row
  }
}

function tableRow(r, cols) {
  return {
    title: r[cols.title],
    version: r[cols.version],
    explicit: r[cols.explicit],
    rating: r[cols.rating],
    clean: r[cols.clean],
    live: r[cols.live],
    studio: r[cols.studio],
    artist: r[cols.artist] || r[cols.albumArtist],
    album: r[cols.album],
    duration: seconds(r[cols.ms], true) ?? seconds(r[cols.duration]),
    reference: publicRef(r[cols.link]) || publicRef(r[cols.video], 'video') || publicRef(r[cols.id], 'id'),
  }
}

function table(text, ext, title, index) {
  const directive = /^sep=([,;\t])(?:\r\n?|\n)/i.exec(text)
  if (directive) text = text.slice(directive[0].length)
  const first = lines(text).next().value || ''
  if (ext === 'txt' && !directive && !first.includes('\t') &&
    !/^"?(?:video ?id|идентификатор видео|id видео)"?(?:[,;]|$)/i.test(first) &&
    !/^"?(?:title|name|playlist(?: name| ?id)?|track\s*(?:name|title|uri)|artist(?: name(?:\(s\))?)?|исполнитель|название|плейлист|идентификатор плейлиста)"?[,;]/i.test(first)) return
  if (first.length > 65_536) fail('IMPORT_INVALID')
  let quoted = false
  let sep = directive?.[1]
  for (const char of first) {
    if (sep) break
    if (char === '"') quoted = !quoted
    if (!quoted && ',;\t'.includes(char)) sep = char
  }
  const input = records(text, sep || ',')
  const header = input.next().value
  if (!header) return
  let columns = columnMap(header)
  // Some Takeout CSVs put a single playlist summary before a second,
  // independent video table. Do not treat summary fields as track names.
  const keys = header.map(normalizeKey)
  if (columns?.video == null && (keys.includes('playlistid') || keys.includes('идентификаторплейлиста')) &&
    (keys.includes('channelid') || keys.includes('идентификаторканала'))) {
    const summary = input.next().value
    const videos = input.next().value
    const tracks = videos && columnMap(videos)
    if (tracks?.video == null) fail('IMPORT_EMPTY')
    title = label(summary[columns?.title ?? columns?.playlist]) || title
    columns = tracks
  }
  const grouped = new Map()
  let count = 0
  function append(record) {
    if (++count > MAX_ROWS) fail('IMPORT_TOO_MANY_ROWS')
    const name = label(record[columns.playlist]) || title
    if (!grouped.has(name)) grouped.set(name, { name, items: [] })
    grouped.get(name).items.push(tableRow(record, columns))
  }
  if (!columns) {
    if (ext !== 'txt' || sep !== '\t' || header.length !== 2 ||
      header.some(s => /cookie|auth|token|password|email|session|secret|пароль/i.test(s))) fail('IMPORT_UNSUPPORTED')
    columns = { artist: 0, title: 1 }
    append(header)
  }
  for (const record of input) append(record)
  return selectPlaylist([...grouped.values()], title, index, null)
}

// Separate from the native path importer: these readers only consume labels,
// never dereference file paths, streaming manifests or media URLs.
function m3u(source, title) {
  function* entries() {
    let current = {}
    for (const line of lines(source)) {
      if (/^#PLAYLIST:/i.test(line)) title = label(line.slice(10)) || title
      else if (/^#EXTINF:/i.test(line)) {
        const comma = line.indexOf(',')
        current = comma < 0 ? {} : splitName(line.slice(comma + 1))
        current.duration = seconds(line.slice(8, comma))
      } else if (/^#EXTART:/i.test(line)) current.artist = line.slice(8)
      else if (/^#EXTALB:/i.test(line)) current.album = line.slice(8)
      else if (!line.startsWith('#')) {
        current.reference ||= publicRef(line)
        yield current
        current = {}
      }
    }
  }
  const result = collect(title, entries())
  result.title = title
  return result
}

function* pls(source) {
  const entries = new Map()
  for (const line of lines(source)) {
    const match = /^(file|title|length)(\d{1,8})\s*=\s*(.*)$/i.exec(line)
    if (!match) continue
    const id = Number(match[2])
    const item = entries.get(id) || {}
    switch (match[1].toLowerCase()) {
      case 'file': item.reference = publicRef(match[3]); break
      case 'title': Object.assign(item, splitName(match[3])); break
      case 'length': item.duration = seconds(match[3]); break
    }
    entries.set(id, item)
    if (entries.size > MAX_ROWS) fail('IMPORT_TOO_MANY_ROWS')
  }
  for (const id of [...entries.keys()].sort((a, b) => a - b)) yield entries.get(id)
}

function trackFields(item) {
  if (typeof item === 'string') return splitName(item)
  if (Number.isSafeInteger(item)) return { reference: publicRef(item, 'id') }
  if (!item || typeof item !== 'object' || item.episode || item.type === 'episode') return
  const nested = item.song || item.track
  const wrapped = item.localTrack || item.item || (nested && typeof nested === 'object' ? nested : item)
  const t = wrapped.attributes || wrapped.snippet || wrapped
  const artists = t.artistName || t.master_metadata_album_artist_name || t.artist || t.artists ||
    t.publisher_metadata?.artist || t.user?.username || t.videoOwnerChannelTitle || t.albumArtistName
  const artist = Array.isArray(artists)
    ? artists.slice(0, 32).map(a => label(a?.name ?? a)).filter(Boolean).join(', ')
    : artists?.name || artists
  const title = t.trackName || t.master_metadata_track_name || t.title || (artist && t.name) || t.track || t.song
  const album = t.albumName || t.master_metadata_album_album_name || t.album?.name || t.album?.title ||
    t.albums?.[0]?.title || t.album
  const soundcloud = t.user?.username != null || t.permalink_url != null || t.publisher_metadata != null
  const reference = publicRef(t.permalink_url || t.trackUri || t.spotify_track_uri || t.external_urls?.spotify || t.uri) ||
    publicRef(t.url || t.link) || publicRef(t.videoId || t.resourceId?.videoId, 'video') ||
    (!title && publicRef(t.trackId ?? t.id, 'id'))
  return {
    title, version: t.version, artist, album, reference,
    explicit: t.explicit ?? t.isExplicit ?? t.is_explicit,
    rating: t.contentWarning ?? t.contentRating,
    clean: t.clean ?? t.isClean,
    live: t.live ?? t.isLive ?? t.is_live,
    studio: t.studio ?? t.isStudio,
    duration: seconds(t.durationMs ?? t.duration_ms ?? t.durationInMillis, true) ?? seconds(t.duration, soundcloud),
  }
}

function selectPlaylist(lists, fallback, index, read = trackFields) {
  if (!lists.length) fail('IMPORT_EMPTY')
  if (!Number.isInteger(index) || index < 0 || index >= lists.length) fail('IMPORT_INDEX')
  const names = lists.map((list, i) => label(list.name) || (lists.length > 1 ? fallback + ' ' + (i + 1) : fallback))
  const selected = lists[index].items
  if (!Array.isArray(selected)) fail('IMPORT_UNSUPPORTED')
  if (selected.length > MAX_ROWS) fail('IMPORT_TOO_MANY_ROWS')
  const result = collect(names[index], read ? selected.map(read) : selected, names.length > 1)
  if (names.length > 1) Object.assign(result, { playlists: names, playlistIndex: index })
  return result
}

function jsonPlaylists(source) {
  // A small byte count alone does not bound nesting or millions of empty arrays.
  let quoted = false, depth = 0, entries = 0
  for (let i = 0; i < source.length; i++) {
    const char = source[i]
    if (quoted && char === '\\') i++
    else if (char === '"') quoted = !quoted
    else if (!quoted) {
      if (char === '[' || char === '{') {
        entries++
        depth++
      } else if (char === ',') entries++
      else if (char === ']' || char === '}') depth--
      if (depth > 48 || entries > MAX_ROWS * 12) fail('IMPORT_INVALID')
    }
  }
  let data
  try {
    data = JSON.parse(source)
  } catch {
    fail('IMPORT_INVALID')
  }
  const root = data?.result ?? data?.response ?? (data?.playlist && typeof data.playlist === 'object' ? data.playlist : data)
  const array = root?.data ?? root?.collection ?? root
  const lists = root?.playlists ?? (Array.isArray(array) && array.length &&
    array.every(p => p?.tracks || p?.items || p?.relationships?.tracks) ? array : [root])
  if (!Array.isArray(lists)) fail('IMPORT_UNSUPPORTED')
  if (lists.length > MAX_ROWS) fail('IMPORT_TOO_MANY_ROWS')
  return lists.map(p => {
    const tracks = p?.relationships?.tracks ?? p?.tracks ?? p?.library?.tracks ?? p
    let items = tracks?.items ?? tracks?.data ?? tracks?.collection ?? tracks
    if (items === p && Array.isArray(p?.likes)) {
      if (p.likes.length > MAX_ROWS) fail('IMPORT_TOO_MANY_ROWS')
      // Only explicit track wrappers in a likes export. Profiles and sets
      // belong in SoundCloud bookmarks, never in the music matching queue.
      const isTrack = (row) => row?.track && typeof row.track === 'object'
      if (p.likes.some(isTrack)) items = p.likes.map(row => isTrack(row) ? row.track : null)
    }
    return { name: p?.name || p?.title || p?.attributes?.name, items }
  })
}

function recordingTitle(item) {
  const title = label(item?.title)
  if (!title || typeof item.version !== 'string' || !item.version.trim()) return title
  const version = label(item.version)
  if (!version) return ''
  const suffix = ' (' + version + ')'
  const name = title.toLowerCase()
  if ([suffix, ' [' + version + ']', ' ' + version].some(part => name.endsWith(part.toLowerCase()))) return title
  return title.length + suffix.length <= 512 ? title + suffix : ''
}

// Do not infer a clean or studio edition from an empty or unknown field.
function flag(value, positive, negative) {
  if (typeof value === 'boolean') return value
  if (value === 0 || value === 1) return value === 1
  if (typeof value !== 'string' || value.length > 32) return
  const text = value.trim().toLowerCase()
  if (text === positive || /^(?:true|yes|да|1)$/.test(text)) return true
  if (text === negative || /^(?:false|no|нет|0)$/.test(text)) return false
}

function edition(row, name, ...values) {
  const yes = values.includes(true)
  const no = values.includes(false)
  if (yes && no) row.editionConflict = true
  else if (yes || no) row[name] = yes
}

function collect(title, items, allowEmpty = false) {
  const rows = []
  let skipped = 0
  for (const item of items) {
    if (rows.length + skipped >= MAX_ROWS) fail('IMPORT_TOO_MANY_ROWS')
    const row = { title: recordingTitle(item), artist: label(item?.artist) }
    row.artist = row.artist.replace(/;\s*/g, ', ')
    const album = label(item?.album)
    if (album) row.album = album
    edition(row, 'explicit',
      flag(item?.explicit, 'explicit', 'clean'),
      flag(item?.rating, 'explicit', 'clean'),
      flag(item?.clean, 'clean') === true ? false : undefined)
    edition(row, 'live',
      flag(item?.live, 'live', 'studio'),
      flag(item?.studio, 'studio') === true ? false : undefined)
    if (item?.duration) row.duration = item.duration
    if (item?.reference) row.reference = item.reference
    if (row.title || row.reference) rows.push(row)
    else skipped++
  }
  if (!allowEmpty && !rows.length) fail('IMPORT_EMPTY')
  return { title, rows, skipped }
}

export function parsePlaylist(input, filename = 'playlist.txt', playlistIndex = 0) {
  if (typeof filename !== 'string' || filename.length > 4096) fail('IMPORT_INVALID')
  const source = decode(input)
  const base = filename.split(/[\\/]/).pop()
  const ext = base.includes('.') ? base.slice(base.lastIndexOf('.') + 1).toLowerCase() : 'txt'
  const title = label(base.replace(/\.[^.]+$/, '')) || 'playlist'
  if (ext === 'json' || (ext === 'txt' && /^\s*(?:\{|\[\s*[\[{"\d])/.test(source)))
    return selectPlaylist(jsonPlaylists(source), title, playlistIndex)
  if (ext === 'xml' || ext === 'wpl' || (ext === 'txt' && /^\s*<(?:\?xml|\?wpl|plist\b|smil\b)/i.test(source)))
    return selectPlaylist(xmlPlaylists(source, MAX_ROWS, fail), title, playlistIndex)
  if (ext === 'csv' || ext === 'tsv' || (ext === 'txt' && !/^\s*(?:#EXTM3U|\[playlist\])/i.test(source))) {
    const result = table(source, ext, title, playlistIndex)
    if (result) return result
  }
  if (playlistIndex !== 0) fail('IMPORT_INDEX')
  if (ext === 'm3u' || ext === 'm3u8' || (ext === 'txt' && /^\s*#EXTM3U/i.test(source))) return m3u(source, title)
  if (ext === 'pls' || (ext === 'txt' && /^\s*\[playlist\]/i.test(source))) return collect(title, pls(source))
  if (ext === 'txt') return collect(title, plain(source))
  fail('IMPORT_UNSUPPORTED')
}
