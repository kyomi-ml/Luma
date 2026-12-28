import assert from 'node:assert/strict'
import { MAX_BYTES, MAX_ROWS, parsePlaylist, cleanPlaylistLabel } from '../src/playlistImport.mjs'
import { documentSource } from '../src/playlistWorker.mjs'
import { portableDocument, publicPlaylist } from '../src/playlistDocuments.mjs'

const expectError = (code, ...args) => assert.throws(() => parsePlaylist(...args), { code })

// Local text lists keep their order and repeated occurrences.
const lines = '\ufeff 1. Квартет — Рассвет\r\n\nArtist - Night sky\r\nAmbient\rКвартет – Рассвет\n'
assert.deepEqual(parsePlaylist(lines, 'D:\\My Lists\\Вечер.txt'), {
  title: 'Вечер',
  rows: [
    { artist: 'Квартет', title: 'Рассвет' },
    { artist: 'Artist', title: 'Night sky' },
    { artist: '', title: 'Ambient' },
    { artist: 'Квартет', title: 'Рассвет' },
  ],
  skipped: 0,
})

// File readers can send an ArrayBuffer or a view over a larger backing buffer.
assert.equal(cleanPlaylistLabel('   Song  (Remix) '), 'Song (Remix)')
assert.equal(cleanPlaylistLabel('C:\\Users\\local.wav'), '')
const expected = parsePlaylist(lines)
const utf16 = Buffer.from(lines, 'utf16le')
for (const input of [
  new TextEncoder().encode(lines).buffer,
  utf16,
  Buffer.from(utf16).swap16(),
  Buffer.concat([Buffer.alloc(7), utf16]).subarray(7),
]) assert.deepEqual(parsePlaylist(input), expected)
assert.equal(MAX_BYTES, 8 * 1024 * 1024)
assert.equal(MAX_ROWS, 50_000)
expectError('IMPORT_INVALID', null)
expectError('IMPORT_ENCODING', new Uint8Array([0xe2, 0x80]))
expectError('IMPORT_ENCODING', new Uint8Array([0xff, 0xfe, 0x41]))
expectError('IMPORT_ENCODING', 'A\u0000B')
expectError('IMPORT_EMPTY', '\n \r\t ')
expectError('IMPORT_TOO_LARGE', new Uint8Array(MAX_BYTES + 1))
expectError('IMPORT_TOO_LARGE', 'ж'.repeat(MAX_BYTES / 2 + 1))
expectError('IMPORT_TOO_MANY_ROWS', 'track\n'.repeat(MAX_ROWS + 1))
assert.equal(parsePlaylist('x\n'.repeat(MAX_ROWS)).rows.length, MAX_ROWS)

// Public references are hints only. Never pass filesystem locations or credentials to a search.
const privateLink = new URL('https://soundcloud.com/a/b')
privateLink.username = 'test'
privateLink.password = 'example'
const privateRows = [
  'C:\\Users\\Tester\\Music\\file.mp3', '\\\\nas\\media\\file.wav', '../private.wav', '/home/test/song',
  'file:///home/test/private.aiff', 'https://other.invalid/private.mp3?sig=example', 'Folder/Song.flac',
  '# comment', 'Cookie: session=example', 'Artist - Authorization: Bearer example', 'X-Api-Key: example',
  'user@example.test', 'C%3A%5CUsers%5CTester', privateLink.href,
  'https://soundcloud.com/test/song/s-PrivateCode', 'A'.repeat(1024),
]
const refs = [
  'spotify:track:0A1B2C3D4E5F6G7H8I9J0K',
  'https://soundcloud.com/name/one?secret_token=example#stage',
  'https://music.youtube.com/watch?v=AbCDe_fg-12&token=example',
  'https://music.yandex.ru/album/123/track/456?utm_source=example',
  'AC/DC – На пути',
]
const safe = parsePlaylist([...refs, ...privateRows].join('\n'), 'public.txt')
assert.deepEqual(safe.rows, [
  { title: '', artist: '', reference: 'spotify:track:0A1B2C3D4E5F6G7H8I9J0K' },
  { title: '', artist: '', reference: 'https://soundcloud.com/name/one' },
  { title: '', artist: '', reference: 'youtube:AbCDe_fg-12' },
  { title: '', artist: '', reference: 'https://music.yandex.ru/album/123/track/456' },
  { title: 'На пути', artist: 'AC/DC' },
])
assert.equal(safe.skipped, privateRows.length - 1) // Comments are not records.
expectError('IMPORT_EMPTY', privateRows.join('\n'))
expectError('IMPORT_UNSUPPORTED', 'unrelated', 'sample.db')

// Exports from Spotify, Yandex, Apple Music and YouTube Takeout.
const spotify = '\ufeffTrack URI,Track Name,Album Name,Artist Name(s),Duration (ms),Added By,Added At\r\n' +
  'spotify:track:abc123,"One, ""Two""\r\nand Three",Disc,One;Two,123456,someone,2019\r\n'
assert.deepEqual(parsePlaylist(spotify, 'Road.CSV'), {
  title: 'Road',
  rows: [{ title: 'One, "Two" and Three', artist: 'One, Two', album: 'Disc', duration: 123.456, reference: 'spotify:track:abc123' }],
  skipped: 0,
})
const russian = 'sep=;\nИсполнитель;Название трека;Альбом;Длительность;Ссылка\nГость;"Время; лето";Один;1:02:03;https://unsafe.invalid/sig\n'
assert.deepEqual(parsePlaylist(russian, 'music.csv').rows, [
  { title: 'Время; лето', artist: 'Гость', album: 'Один', duration: 3723 },
])
const appleText = '\ufeffName\tArtist\tAlbum Artist\tAlbum\tTime\tLocation\rSong\tSinger\tBand\tRecord\t160\tC:\\Users\\Me\\Secret.mp3\r'
for (const ext of ['tsv', 'txt']) {
  assert.deepEqual(parsePlaylist(Buffer.from(appleText, 'utf16le'), 'list.' + ext).rows,
    [{ title: 'Song', artist: 'Singer', album: 'Record', duration: 160 }])
}
const takeout = 'Video ID,Time Added\nAbCDe_fg-12,2020-01-02T00:00:00Z\n,2022-01-02\n'
assert.deepEqual(parsePlaylist(takeout, 'Takeout.csv'), {
  title: 'Takeout', rows: [{ title: '', artist: '', reference: 'youtube:AbCDe_fg-12' }], skipped: 1,
})
// Older Takeout files keep the playlist summary and the video table together.
// The playlist name, description, channel and timestamps are never tracks.
const summary = 'Playlist Id,Channel Id,Time Created,Time Updated,Title,Description,Visibility\r\n' +
  'PL1,CH1,2021,2022,"Set, one","Private note\r\nnot a song",Private\r\n'
for (const name of ['Takeout.csv', 'paste.txt']) {
  const file = summary + '\r\nVideo Id,Time Added\r\nAbCDe_fg-12,2021\r\nAbCDe_fg-12,2022\r\n'
  assert.deepEqual(parsePlaylist(file, name), {
    title: 'Set, one', skipped: 0,
    rows: Array(2).fill({ title: '', artist: '', reference: 'youtube:AbCDe_fg-12' }),
  })
  expectError('IMPORT_EMPTY', summary, name)
  expectError('IMPORT_EMPTY', summary + 'Video Id,Time Added\n', name)
}
assert.deepEqual(parsePlaylist(summary.replace('Set, one', 'https://private.invalid') +
  'Video Id,Video Title,Artist\nAbCDe_fg-12,Light,Signal', 'Example.csv'), {
  title: 'Example', skipped: 0,
  rows: [{ title: 'Light', artist: 'Signal', reference: 'youtube:AbCDe_fg-12' }],
})
assert.deepEqual(parsePlaylist('Playlist Id,Video Id,Time Added\nPL1,AbCDe_fg-12,2021', 'video.csv').rows,
  [{ title: '', artist: '', reference: 'youtube:AbCDe_fg-12' }])
expectError('IMPORT_INVALID', 'Artist,Title\nName,"Unclosed', 'list.csv')
expectError('IMPORT_UNSUPPORTED', 'Account,Email\nJohn,a@example.com', 'other.csv')

// Delimiter detection must ignore quoted separators, even in unrelated columns.
const exports = [
  ['"Title","Artist","Album","Description;source","Duration","ISRC"\nGlass,Sound,Set,x,03:00,XXAA00000001', 'csv'],
  ['Title;Artist;Album;Description;Duration;ISRC\nGlass;Sound;Set;x;180,0;XXAA00000001', 'csv'],
  ['Track title\tArtist name\tAlbum title\tDuration (sec)\tISRC\nGlass\tSound\tSet\t180\tXXAA00000001', 'tsv'],
]
for (const [file, ext] of exports) assert.deepEqual(parsePlaylist(file, 'tidal.' + ext).rows,
  [{ artist: 'Sound', title: 'Glass', album: 'Set', duration: 180, reference: 'XXAA00000001' }])
assert.equal(parsePlaylist('Video ID\nAbCDe_fg-12', 'YouTube.csv').rows[0].reference, 'youtube:AbCDe_fg-12')
for (const heading of ['Video ID', 'Идентификатор видео']) {
  assert.deepEqual(parsePlaylist(heading + '\nAbCDe_fg-12').rows, [
    { title: '', artist: '', reference: 'youtube:AbCDe_fg-12' },
  ])
}
assert.deepEqual(parsePlaylist('Artist Name(s),Track Name\nOne;Two,Light').rows, [
  { title: 'Light', artist: 'One, Two' },
])
assert.equal(parsePlaylist('Title,Artist\n,Lost\nFine,Another', 'list.csv').skipped, 1)
expectError('IMPORT_INVALID', 'Title,Artist\nx' + ','.repeat(513), 'many.csv')

// Spotify's account archive may contain several playlists. Selection never concatenates them.
const archive = JSON.stringify({ playlists: [
  { name: 'Walk', items: [
    { track: { trackName: 'North', artistName: 'Maps', albumName: 'Sky', trackUri: 'spotify:track:abc' } },
    { track: null, episode: { episodeName: 'Podcast' } },
    { localTrack: { trackName: 'East', artistName: 'Maps' } },
  ] },
  { name: 'Night', tracks: { items: [
    { track: { name: 'Sky', artists: [{ name: 'One' }, { name: 'Two' }], duration_ms: 123000 } },
  ] } },
] })
assert.deepEqual(parsePlaylist(archive, 'Playlist1.json'), {
  title: 'Walk', playlists: ['Walk', 'Night'], playlistIndex: 0, skipped: 1,
  rows: [
    { title: 'North', artist: 'Maps', album: 'Sky', reference: 'spotify:track:abc' },
    { title: 'East', artist: 'Maps' },
  ],
})
assert.deepEqual(parsePlaylist(archive, 'Playlist1.json', 1), {
  title: 'Night', playlists: ['Walk', 'Night'], playlistIndex: 1, skipped: 0,
  rows: [{ title: 'Sky', artist: 'One, Two', duration: 123 }],
})
for (const index of [-1, 2, 0.5, '1']) expectError('IMPORT_INDEX', archive, 'Playlist1.json', index)
const library = { tracks: [{ artist: 'Sky', track: 'Blue', album: 'Day', uri: 'spotify:track:example' }] }
assert.deepEqual(parsePlaylist(JSON.stringify(library), 'YourLibrary.json').rows, [
  { title: 'Blue', artist: 'Sky', album: 'Day', reference: 'spotify:track:example' },
])

// Public metadata shapes from library, playlist and likes exports.
const formats = [
  [
    { result: { title: 'Я', tracks: [{ track: {
      title: 'Вид', artists: [{ name: 'Эхо' }], albums: [{ title: 'Море' }], durationMs: 120300,
    } }] } },
    { title: 'Вид', artist: 'Эхо', album: 'Море', duration: 120.3 },
  ],
  [
    { response: { count: 1, items: [{ artist: 'Голос', title: 'Свет', duration: 240, url: 'https://private.invalid/a?token=secret' }] } },
    { title: 'Свет', artist: 'Голос', duration: 240 },
  ],
  [
    { collection: [{ track: { kind: 'track', title: 'Field', user: { username: 'Recorder' }, duration: 38000,
      permalink_url: 'https://soundcloud.com/recorder/field?si=referral' } }] },
    { title: 'Field', artist: 'Recorder', duration: 38, reference: 'https://soundcloud.com/recorder/field' },
  ],
  [
    { tracks: { data: [{ title: 'Dee', artist: { name: 'Band' }, album: { title: 'Mix' }, duration: 260 }] } },
    { title: 'Dee', artist: 'Band', album: 'Mix', duration: 260 },
  ],
  [
    { items: [{ item: { title: 'Tide', artists: [{ name: 'Ocean' }], album: { title: 'Water' } } }] },
    { title: 'Tide', artist: 'Ocean', album: 'Water' },
  ],
  [
    { data: [{ attributes: { name: 'Bee', artistName: 'Garden', albumName: 'Flowers', durationInMillis: 44000 } }] },
    { title: 'Bee', artist: 'Garden', album: 'Flowers', duration: 44 },
  ],
  [
    [{ videoId: 'AbCDe_fg-12' }],
    { title: '', artist: '', reference: 'youtube:AbCDe_fg-12' },
  ],
  [
    { items: [{ snippet: { title: 'Wind', videoOwnerChannelTitle: 'Air', resourceId: { videoId: 'AbCDe_fg-12' } } }] },
    { title: 'Wind', artist: 'Air', reference: 'youtube:AbCDe_fg-12' },
  ],
  [
    [{ master_metadata_track_name: 'West', master_metadata_album_artist_name: 'Maps', master_metadata_album_album_name: 'Atlas', ms_played: 1000 }],
    { title: 'West', artist: 'Maps', album: 'Atlas' },
  ],
  [
    [{ id: '345' }],
    { title: '', artist: '', reference: '345' },
  ],
]
for (const [file, row] of formats) {
  assert.deepEqual(parsePlaylist(JSON.stringify(file), 'list.json').rows, [row])
}
// A Yandex library can contain references only. SoundCloud likes may wrap
// tracks alongside sets, so never use a set or profile as a song.
assert.deepEqual(parsePlaylist(JSON.stringify({ result: { library: { tracks: [
  { id: '123', albumId: '4', timestamp: '2021' },
] } } }), 'likes.json').rows, [{ title: '', artist: '', reference: '123' }])
assert.deepEqual(parsePlaylist(JSON.stringify({ likes: [
  { track: { title: 'Light', user: { username: 'Signal' }, duration: 58000 } },
  { playlist: { title: 'Set', id: 11 } },
  { user: { username: 'Private' }, id: 33 },
] }), 'SoundCloud.json'), {
  title: 'SoundCloud', rows: [{ title: 'Light', artist: 'Signal', duration: 58 }], skipped: 2,
})
expectError('IMPORT_UNSUPPORTED', '{"likes":[{"title":"Not a music list"}]}', 'account.json')
// Preserve the recording version in Yandex exports, even when the studio
// and live performances have exactly the same title, artist and duration.
const versioned = { result: { tracks: [
  { track: { title: 'Light', version: 'Live', artists: [{ name: 'Signal' }], durationMs: 120000 } },
  { track: { title: 'Light (Live)', version: 'live', artists: [{ name: 'Signal' }], durationMs: 120000 } },
  { track: { title: 'Light', version: 'file:///private', artists: [{ name: 'Signal' }] } },
] } }
assert.deepEqual(parsePlaylist(JSON.stringify(versioned), 'Set.json'), {
  title: 'Set', skipped: 1, rows: Array(2).fill({ title: 'Light (Live)', artist: 'Signal', duration: 120 }),
})
assert.deepEqual(parsePlaylist('Title,Artist,Version\nLight,Signal,Live\nLight [Live],Signal,Live', 'Set.csv').rows, [
  { title: 'Light (Live)', artist: 'Signal' }, { title: 'Light [Live]', artist: 'Signal' },
])
const song = { title: 'Sky', artist: 'Signal' }
const marked = [{ ...song, explicit: true, live: false }, { ...song, explicit: false, live: true }, song]
const invalidFlags = { ...song, explicit: 'private-value', live: { token: 'private-value' } }
const source = documentSource({ title: 'Versions', tracks: [marked[0], marked[1], invalidFlags] })
assert.doesNotMatch(JSON.stringify(source), /private-value/)
assert.deepEqual(publicPlaylist(source).rows,
  marked.map((row, position) => ({ ...row, position, album: '' })))
for (const format of ['json', 'csv']) {
  const { text, bytes, count } = portableDocument(source, 'playlist-' + format)
  assert.equal(bytes, Buffer.byteLength(text))
  assert.equal(count, marked.length)
  assert.deepEqual(parsePlaylist(text, 'Versions.' + format).rows, marked)
}
assert.deepEqual(parsePlaylist(JSON.stringify({ tracks: [
  { track: { ...song, contentWarning: 'explicit', live: false } },
  { attributes: { ...song, contentRating: 'clean', isLive: true } },
  invalidFlags,
] }), 'versions.json').rows, marked)
assert.deepEqual(parsePlaylist(
  'Title,Artist,Explicit,Live\nSky,Signal,TRUE,0\nSky,Signal,false,1\nSky,Signal,unknown,',
  'versions.csv',
).rows, marked)
assert.deepEqual(parsePlaylist('Title,Artist,Clean\nSky,Signal,Yes', 'clean.csv').rows,
  [{ ...song, explicit: false }])
const conflict = { ...song, editionConflict: true }
assert.deepEqual(parsePlaylist(
  'Title,Artist,Explicit,Clean\nSky,Signal,true,true\nSky,Signal,false,true', 'versions.csv',
).rows, [conflict, { ...song, explicit: false }])
assert.deepEqual(parsePlaylist(JSON.stringify({ tracks: [
  { ...song, explicit: false, contentWarning: 'explicit' },
  { ...song, studio: true, live: true },
] }), 'versions.json').rows, [conflict, conflict])
const emptyFirst = [{ name: 'A', tracks: [] }, { title: 'B', tracks: ['Band – Song'] }]
assert.deepEqual(parsePlaylist(JSON.stringify(emptyFirst), 'lists.json').rows, [])
assert.deepEqual(parsePlaylist(JSON.stringify(emptyFirst), 'lists.json', 1).rows, [{ title: 'Song', artist: 'Band' }])

// Refuse malformed and pathological documents before constructing unbounded structures.
expectError('IMPORT_INVALID', '{bad json}', 'list.json')
expectError('IMPORT_INVALID', '{"tracks":' + '['.repeat(80) + ']'.repeat(80) + '}', 'deep.json')
expectError('IMPORT_UNSUPPORTED', '{"user":{"name":"private"}}', 'profile.json')
expectError('IMPORT_TOO_MANY_ROWS', '{"tracks":[' + 'null,'.repeat(MAX_ROWS) + 'null]}', 'large.json')
const redacted = JSON.stringify({ tracks: [
  { title: 'Private', artist: 'Authorization: Bearer abc', album: 'D:\\secret', token: 'test' },
  { title: 'file:///home/test/private.aiff' },
  { title: 'https://unknown.example/test?token=example' },
  { artist: 'ID', title: 'spotify:track:abc', uri: 'spotify:track:abc' },
  { title: 'Name', artists: [{ name: '__proto__' }, { name: null }], album: 'API_KEY=example' },
  { artist: 'Leak', title: 'name=value', uri: 'https://example.test/hidden' },
  { track: undefined, __proto__: { title: 'Unexpected' } },
  { title: 'Good', artist: ['One', 'Two'], duration: 1.5 },
] })
assert.deepEqual(parsePlaylist(redacted, 'profile.json'), {
  title: 'profile', skipped: 4, rows: [
    { title: 'Private', artist: '' }, { title: '', artist: 'ID', reference: 'spotify:track:abc' },
    { title: 'Name', artist: '__proto__' }, { title: 'Good', artist: 'One, Two', duration: 1.5 },
  ],
})
assert.deepEqual(parsePlaylist(archive).rows, parsePlaylist(archive, 'list.json').rows)
assert.deepEqual(parsePlaylist('Artist,Title\nOne,Song').rows, [{ title: 'Song', artist: 'One' }])

// Extended local and radio lists contribute metadata only. File locations never become track names.
const m3u = [
  '#EXTM3U', '#PLAYLIST:Drive', '#EXTINF:126.5,One – First', '#EXTALB:Start', 'C:\\private\\1.mp3',
  '#EXTINF:-1,Second', '#EXTART:Two', 'file:///home/test/private.aiff',
  '#EXTVLCOPT:http-referrer=https://secret.invalid', '\\\\nas\\media\\lost.flac', 'https://youtu.be/AbCDe_fg-12?si=123',
].join('\r\n')
const metadata = [
  { title: 'First', artist: 'One', duration: 126.5, album: 'Start' },
  { title: 'Second', artist: 'Two' },
  { title: '', artist: '', reference: 'youtube:AbCDe_fg-12' },
]
for (const name of ['Drive.m3u', 'file.m3u8', 'playlist.txt']) {
  assert.deepEqual(parsePlaylist(m3u, name), { title: 'Drive', rows: metadata, skipped: 1 })
}
const pls = '[playlist]\nNumberOfEntries=999999999\nfile2=/secret/two.mp3\nTitle2=Two - Second\nLength2=-1\n' +
  'Title1=One - First\nLength1=126\nFile1=C:\\private\\one.wav\nFile3=local.mp3\nVersion=2'
assert.deepEqual(parsePlaylist(pls, 'Drive.pls'), {
  title: 'Drive', rows: [{ artist: 'One', title: 'First', duration: 126 }, { artist: 'Two', title: 'Second' }], skipped: 1,
})
expectError('IMPORT_EMPTY', '[playlist]\nFile1=C:\\private\\1.mp3', 'unknown.pls')

// iTunes stores one indexed track dictionary and separate playlists of ordered track IDs.
const appleDTD = '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">'
const trackTable = '<key>Tracks</key><dict>' +
  '<key>7</key><dict><key>Name</key><string>A &amp; B</string><key>Artist</key><string>&#1051;&#x435;с</string>' +
  '<key>Album</key><string>One</string><key>Total Time</key><integer>48000</integer><key>Location</key><string>file:///Users/private</string></dict>' +
  '<key>4</key><dict><key>Name</key><string><![CDATA[Sky < Rain]]></string><key>Album Artist</key><string>DJ</string></dict></dict>'
const iList = (name, ids) => '<dict><key>Name</key><string>' + name + '</string><key>Playlist Items</key><array>' +
  ids.map(id => '<dict><key>Track ID</key><integer>' + id + '</integer></dict>').join('') + '</array></dict>'
const itunes = '<?xml version="1.0" encoding="UTF-8"?>\n' + appleDTD +
  '<plist version="1.0"><dict>' + trackTable + '<key>Playlists</key><array>' +
  '<dict><key>Name</key><string>Folder</string><key>Folder</key><true/></dict>' +
  iList('B', [7, 4, 7, 99]) + iList('A', [4]) + '</array></dict></plist>'
const first = { title: 'A & B', artist: 'Лес', album: 'One', duration: 48 }
const second = { title: 'Sky < Rain', artist: 'DJ' }
assert.deepEqual(parsePlaylist(itunes, 'itunes.xml'), {
  title: 'B', playlists: ['B', 'A'], playlistIndex: 0, rows: [first, second, first], skipped: 1,
})
assert.deepEqual(parsePlaylist(itunes, 'library.xml', 1).rows, [second])
assert.deepEqual(parsePlaylist('<plist><dict>' + trackTable + '</dict></plist>', 'tracks.xml').rows, [first, second])

// WPL may contain just paths. Use explicit labels or a safe public reference only.
const wpl = '<?wpl version="1.0"?><smil><head><title>Studio &amp; Live</title></head><body><seq>' +
  '<media src="D:\\user\\1.mp3" Title="One" Artist="A &amp; B" Album="Sky" />' +
  '<media src="https://soundcloud.com/one/two?si=referral" />' +
  '<media src="D:\\user\\2.mp3" tid="private" /></seq></body></smil>'
assert.deepEqual(parsePlaylist(wpl, 'set.wpl'), {
  title: 'Studio & Live', skipped: 1,
  rows: [{ title: 'One', artist: 'A & B', album: 'Sky' }, { title: '', artist: '', reference: 'https://soundcloud.com/one/two' }],
})
for (const xml of [
  '<!DOCTYPE plist SYSTEM "file:///sensitive"><plist/>',
  '<!DOCTYPE plist [<!ENTITY x "x">]><plist/>',
  '<!ENTITY foo "x"><smil/>',
  '<smil><title>&foo;</title></smil>',
  '<?xml-stylesheet href="file:///private"?><plist/>',
]) expectError('IMPORT_UNSAFE_XML', xml, 'test.xml')
for (const xml of [
  '<plist><dict></plist>', '<plist><dict>', '<smil><media src="bad></smil>',
  '<smil><title>&#xD800;</title></smil>', '<plist/ >', '<plist>' + '<array>'.repeat(41),
]) expectError('IMPORT_INVALID', xml, 'test.xml')
expectError('IMPORT_UNSUPPORTED', '<document/>', 'document.xml')

// Pasted spreadsheet columns use Artist <TAB> Title. Exported groups remain separate.
assert.deepEqual(parsePlaylist('Группа\tВесна\nПевец\tВчера').rows, [
  { title: 'Весна', artist: 'Группа' }, { title: 'Вчера', artist: 'Певец' },
])
const byList = 'Playlist Name,Track Name,Artist Name(s)\nNight,River,Sea;Rain\nDay,Sun,Sky\nNight,River,Sea;Rain'
assert.deepEqual(parsePlaylist(byList, 'combined.csv'), {
  title: 'Night', skipped: 0, playlists: ['Night', 'Day'], playlistIndex: 0,
  rows: [{ title: 'River', artist: 'Sea, Rain' }, { title: 'River', artist: 'Sea, Rain' }],
})
assert.equal(parsePlaylist(byList, 'combined.csv', 1).rows[0].title, 'Sun')
expectError('IMPORT_INDEX', byList, 'combined.csv', 2)
expectError('IMPORT_UNSUPPORTED', 'Cookie\tValue\nexample\tsecret')
const appleLists = { data: ['Day', 'Night'].map(name => ({
  attributes: { name }, relationships: { tracks: { data: [{ attributes: { artistName: 'DJ', name } }] } },
})) }
assert.deepEqual(parsePlaylist(JSON.stringify(appleLists), 'library.json', 1).rows, [{ title: 'Night', artist: 'DJ' }])

// A copied ID, URL or cookie export must never become an artist or title.
const sensitive = [
  'Artist - https://invalid.example/name?token=value', 'Title - private\\relative.mp3', 'file:/home/hidden',
  '.example.test\tTRUE\t/\tFALSE\t0\tSESSION\tEXAMPLE', 'Cookie: test=sample',
  'Artist - ／home／test／private', 'User - ====metadata==', 'refresh_token: x',
  'content://documents/title', 'Bearer abc', 'Set-Cookie: SID=123', 'https://soundcloud.com/user/s-private',
  'a%252fb%252fc', 'C:\\Users\\Tester\\private.wav',
]
const onlyNames = parsePlaylist(['Band – Safe', ...sensitive].join('\n'))
assert.deepEqual(onlyNames.rows, [{ title: 'Safe', artist: 'Band' }])
assert.equal(onlyNames.skipped, sensitive.length)
const ids = parsePlaylist('AbCDe_fg-12\n0A1B2C3D4E5F6G7H8I9J0K\nArtist - 1984')
assert.equal(ids.rows.length, 3)
assert.deepEqual(ids.rows.map(x => x.title), ['', '', '1984'])
expectError('IMPORT_INVALID', 'A'.repeat(70000) + ',Title\nA,One', 'bad.csv')
assert.equal(parsePlaylist('Title,Artist,Duration\nSong,AC/DC,1:99', 'd.csv').rows[0].duration, undefined)
assert.equal(parsePlaylist('Title,Artist\nName,AC/DC', 'd.csv').rows[0].artist, 'AC/DC')

// Bound entity-heavy XML and reject oversized CSV records before expanding escaped fields.
expectError('IMPORT_INVALID', '<smil><head><title>' + '&amp;'.repeat(15000) +
  '</title></head><body><media title="Safe" /></body></smil>', 'big.wpl')
expectError('IMPORT_INVALID', 'Title,Artist\n"Song","' + '""'.repeat(40000) + '"', 'huge.csv')
expectError('IMPORT_UNSAFE_XML', '<!DOCTYPE plist PUBLIC "unknown" "http://example.test/"><plist/>', 'unsafe.xml')
expectError('IMPORT_INVALID', '<plist><dict><key>invalid</key></dict></plist>', 'bad.xml')
expectError('IMPORT_TOO_MANY_ROWS', 'Artist,Title\n' + 'One,Song\n'.repeat(MAX_ROWS + 1), 'big.csv')

// Field aliases in provider-specific exports; media duration must never be inferred from time played.
assert.deepEqual(parsePlaylist(
  'Video ID,Music Song Title,Music Artist Name,Music Album Title\nAbCDe_fg-12,Sound,Artist,Record',
  'YouTube Music.csv',
).rows, [{ title: 'Sound', artist: 'Artist', album: 'Record', reference: 'youtube:AbCDe_fg-12' }])
assert.deepEqual(parsePlaylist('{"tracks":[{"song":"Song","artist":"Actor","duration":130}]}', 'list.json').rows,
  [{ title: 'Song', artist: 'Actor', duration: 130 }])
console.log('PASS playlist imports: delimited text, JSON, iTunes, WPL, PLS, EXTINF, encodings, limits and redaction')
