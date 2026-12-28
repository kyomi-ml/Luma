import assert from 'node:assert/strict'
import { listLinks, matchLinks, readLinks, maxLinks, exportLinks } from '../src/soundCloudLinks.mjs'
const author = 'https://soundcloud.com/test-musician'
const track = author + '/test-title'
const list = author + '/sets/example'
const other = author + '/something'
const unsafe = [
  author + '/private/s-secret',
  author + '/track?secret_token=123',
  'https://on.soundcloud.com/ShortCode',
  'http://soundcloud.com/artist/track',
  'https://soundcloud.com@invalid.example/foo',
  'https://not-soundcloud.com/a/b',
  'https://soundcloud.com/you/likes',
  'https://soundcloud.com/a/sets/secret/s-abcdefg',
  'https://soundcloud.com/test-musician?access_token=mytoken',
]
const summary = readLinks([track, track + '?si=discard', ...unsafe, list].join('\n'), [])
assert.deepEqual(summary.links, [
  { url: track, group: 'tracks' },
  { url: list, group: 'playlists' },
])
assert.equal(summary.duplicates, 1)
assert.ok(!JSON.stringify(summary).includes('secret'))
assert.deepEqual(
  readLinks(['Name,Permalink', '"A name, split","' + track + '?utm_source=clipboard"'].join('\r\n'), [])
    .links,
  [{ url: track, group: 'tracks' }],
)
const data = JSON.stringify({
  likes: [
    { track: { permalink_url: other, sharing: 'public', secret_data: 'omitted' } },
    { track: { permalink_url: track } },
  ],
  reposts: [
    { playlist: { permalink_url: list } },
    { track: { permalink_url: author + '/nope', sharing: 'private' } },
  ],
  following: [{ permalink_url: author }],
  avatar_url: 'https://example.test/ignore',
  password: 'private',
})
const result = readLinks(data, [{ url: other, group: 'likes' }])
assert.equal(result.duplicates, 1)
assert.deepEqual(result.links, [
  { url: track, group: 'likes' },
  { url: list, group: 'reposts' },
  { url: author, group: 'users' },
])
assert.deepEqual(matchLinks(result.links, 'Test Title', 'soundcloudSearch'), [result.links[0]])
assert.deepEqual(matchLinks(result.links, 'Test musician', 'soundcloudPeople'), [result.links[2]])
assert.deepEqual(matchLinks(result.links, 'Example', 'soundcloudSets'), [result.links[1]])
assert.deepEqual(matchLinks(result.links, '', 'reposts'), [result.links[1]])
assert.deepEqual(matchLinks(result.links, '', 'likes'), [result.links[0]])
assert.deepEqual(matchLinks(result.links, 'Bearer example', 'all'), [])
assert.deepEqual(
  listLinks([
    { url: track + '?si=123', group: 'reposts', extra: 42 },
    { url: track },
    ...unsafe.map((url) => ({ url })),
  ]),
  [{ url: track, group: 'reposts' }],
)
assert.deepEqual(readLinks(exportLinks(result.links), []).links, result.links)
assert.equal(JSON.stringify(result.links).includes('private'), false)
assert.deepEqual(
  readLinks(
    JSON.stringify({
      tracks: [
        { url: track, private: true },
        { url: other, secret_token: 'secret' },
      ],
    }),
    [],
  ).links,
  [],
)
assert.throws(() => readLinks(' '.repeat(1024 * 1024 + 1), []), /limit/)
assert.throws(() => readLinks('{"broken":', []), /format/)
assert.equal(listLinks(null).length, 0)
const batch = Array.from({ length: maxLinks + 10 }, (_, i) => author + '/test-' + i).join('\n')
assert.equal(readLinks(batch, []).links.length, maxLinks)
assert.equal(readLinks(batch, []).overflow, 10)
assert.equal(readLinks(track, readLinks(batch, []).links).overflow, 1)
console.log(
  'PASS public bookmarks, text, CSV, JSON, likes, reposts, consent filters, canonicalization and limits',
)
