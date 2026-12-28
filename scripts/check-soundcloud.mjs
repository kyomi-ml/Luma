// No real endpoints, account tokens or SoundCloud recordings in this suite.
import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { publicEmbedId, soundCloudActions } from '../desktop/soundcloud.mjs'
import { soundCloudFrame, soundCloudIntent, soundCloudLink, soundCloudQuery } from '../src/soundcloud.mjs'
const track = 'https://soundcloud.com/test-account/test-recording'
const list = 'https://soundcloud.com/test-account/sets/test-list'
const short = 'https://on.soundcloud.com/ShortTest1'
const creator = 'https://soundcloud.com/test-account'
assert.deepEqual(soundCloudLink(creator), { kind: 'users', url: creator })
assert.equal(
  new URL(soundCloudFrame({ url: creator, kind: 'users', id: '56' }, true)).searchParams.get('show_comments'),
  'true',
)
for (const value of [
  track,
  track + '/?si=abc&utm_medium=share#t=0:20',
  track.slice(8),
  track.replace('://', '://m.'),
  track.replace('://', '://www.'),
]) {
  assert.equal(soundCloudIntent(value), true)
  assert.deepEqual(soundCloudLink(value), { kind: 'tracks', url: track })
}
assert.equal(soundCloudLink(short).kind, 'short')
assert.equal(soundCloudLink(list).kind, 'playlists')
assert.equal(soundCloudQuery('  Nina & Rose  '), 'Nina & Rose')
for (const value of [
  'Bearer placeholder',
  'api_key=placeholder',
  'ｓｅｓｓｉｏｎｉｄ＝123',
  'invalid@example.com',
  'https://example.com/',
  'C:\\Users\\Me',
  'x'.repeat(161),
  'https://soundcloud.com/a/b/s-private',
]) {
  assert.equal(soundCloudQuery(value), '')
}
const invalid = [
  '',
  'http://soundcloud.com/a/b',
  'https://soundcloud.com.evil.example/a/b',
  'https://evil@soundcloud.com/a/b',
  'https://soundcloud.com@evil.example/a/b',
  'https://soundcloud.com:443/a/b',
  'file:///soundcloud.com/a/b',
  'https://soundcloud.com/you/likes',
  'soundcloud.com/a/sets',
  'soundcloud.com/a/likes',
  'soundcloud.com/a/%2e%2e/b',
  'soundcloud.com/a/b/s-private',
  list + '/s-private',
  'soundcloud.com/%25/b',
  'soundcloud.com/a/b\\c',
  'https://api.soundcloud.com/tracks/1',
  'soundcloud.com/a/b?secret_token=removed',
  track + '?%73ecret_Token=x',
  track + '?access_token=test',
  'soundcloud.com/a/../b',
  short + '/path',
  track + '\u0000',
  null,
  [],
  {},
  '<iframe src="anything">',
]
for (const value of invalid) assert.equal(soundCloudLink(value), null, String(value))
const data = (kind = 'tracks', id = '123') =>
  '<iframe width="100%" src="https://w.soundcloud.com/player/?url=' +
  encodeURIComponent('https://api.soundcloud.com/' + kind + '/' + id) +
  '&amp;show_artwork=true"></iframe>'
assert.equal(publicEmbedId(data(), 'tracks'), '123')
assert.equal(publicEmbedId(data('users'), 'users'), '123')
assert.equal(publicEmbedId(data('users'), 'tracks'), null)
assert.equal(publicEmbedId(data('playlists'), 'tracks'), null)
assert.equal(publicEmbedId(data('tracks', '123?secret_token=test'), 'tracks'), null)
assert.equal(
  publicEmbedId(data().replace('w.soundcloud.com', 'w.soundcloud.com.evil.invalid'), 'tracks'),
  null,
)
assert.equal(publicEmbedId(data().replace('api.soundcloud.com', 'example.com'), 'tracks'), null)
assert.equal(soundCloudFrame({ url: track, id: '1&bad', kind: 'tracks' }), '')
const calls = []
const { soundcloud } = soundCloudActions(async (input, init) => {
  calls.push(input)
  assert.equal(init.redirect, 'manual')
  assert.equal(init.credentials, 'omit')
  if (input === short) {
    assert.equal(init.method, 'HEAD')
    return Response.redirect(list + '?si=test', 302)
  }
  const u = new URL(input)
  assert.equal(u.origin + u.pathname, 'https://soundcloud.com/oembed')
  const url = u.searchParams.get('url')
  assert([track, list].includes(url))
  return Response.json({
    html: data(url === track ? 'tracks' : 'playlists') + '<script>ignored</script>',
    title: 'ignored',
  })
})
for (const bad of invalid) assert.deepEqual(await soundcloud(bad, randomUUID()), { error: 'invalid' })
assert.equal(calls.length, 0)
for (const item of [track, list, short]) {
  const result = await soundcloud(item + '?utm_source=fake', randomUUID())
  assert.deepEqual(result, {
    url: item === track ? track : list,
    kind: item === track ? 'tracks' : 'playlists',
    id: '123',
  })
  const frame = new URL(soundCloudFrame(result))
  assert.equal(frame.origin + frame.pathname, 'https://w.soundcloud.com/player/')
  assert.equal(frame.searchParams.get('url'), 'https://api.soundcloud.com/' + result.kind + '/123')
  assert.equal(frame.searchParams.get('auto_play'), 'false')
}
assert.equal(calls.length, 4)
assert(!calls.join('').includes('fake'))
for (const [result, error] of [
  [Response.redirect('https://example.invalid/x'), 'short'],
  [Response.redirect(track + '/s-private'), 'short'],
  [new Response(null, { status: 429 }), 'busy'],
  [new Response(null, { status: 503 }), 'network'],
  [new Response(null, { status: 403 }), 'unavailable'],
  [new Response(data()), 'unavailable'],
  [Response.json({ html: 'a'.repeat(65537) }), 'unavailable'],
  [Response.json({ html: '<script>blocked</script>' }), 'unavailable'],
]) {
  let n = 0
  const actions = soundCloudActions(async () => {
    n++
    return result
  })
  assert.deepEqual(await actions.soundcloud(error === 'short' ? short : track, randomUUID()), { error })
  assert.equal(n, 1)
}
const actions = soundCloudActions(
  async (_url, { signal }) =>
    new Promise((resolve, reject) => {
      signal.addEventListener('abort', () => reject(new Error('abort')), { once: true })
    }),
  50,
)
const ticket = randomUUID()
const cancelled = actions.soundcloud(track, ticket)
actions.soundcloudCancel(ticket)
assert.deepEqual(await cancelled, { error: 'network' })
assert.deepEqual(await actions.soundcloud(list, randomUUID()), { error: 'network' })
console.log(
  'PASS public SoundCloud links, short links, bounded metadata, privacy, error, timeout, cancellation and official frame only',
)
