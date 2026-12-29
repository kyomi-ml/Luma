import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { EventEmitter } from 'node:events'
import { request } from 'node:http'
import { presence } from '../desktop/bridge.mjs'
import { obsSource } from '../desktop/obs.mjs'
import { discordCoverEnabled, mediaState, mediaText, mediaCover, mediaAction } from '../src/mediaState.mjs'
import { listenReport, receipt, reportDocument, reportPeriod } from '../src/manualListens.mjs'
import { createListening } from '../src/listening.mjs'

const cover = 'https://avatars.yandex.net/get-music-content/100/a.1/400x400'
const track = { id: 'opaque', title: 'Synthetic', artist: 'AC/DC', album: 'Test', cover, seconds: 208 }
const actions = []
const player = {
  active: track,
  playing: true,
  elapsed: 200,
  duration: 202,
  rate: 1.1,
  toggle: () => actions.push('toggle'),
  step: (n) => actions.push(n),
  seek: (n) => actions.push(n),
}
assert.equal(mediaState(player).status, 'playing')
assert.equal(mediaState({ ...player, transportStatus: { kind: 'stalled' } }).status, 'loading')
assert.equal(mediaState({ ...player, playing: false }).status, 'paused')
assert.equal(mediaState({}).status, 'stopped')
assert.equal(mediaState({ ...player, elapsed: NaN }).position, 0)
assert.equal(mediaState({ ...player, elapsed: Infinity }).position, 0)
assert.equal(mediaState({ ...player, elapsed: 254 }).position, 202)
assert.equal(mediaState({ ...player, rate: NaN }).rate, 1)
assert.equal(mediaState({ ...player, nextSlot: -1 }).canNext, false)
assert.equal(mediaState({ ...player, nextSlot: 0, manualNextSlot: -1 }).canNext, false)
assert.equal(mediaState({ ...player, nextSlot: -1, suggestion: track }).canNext, true)
assert.equal(mediaState({ ...player, nextSlot: -1, finite: true, suggestion: track }).canNext, false)
assert.equal(mediaAction({ ...player, nextSlot: -1 }, 'next'), false)
assert.equal(mediaState({ ...player, active: { ...track, file: 'secret' } }).title, '')
assert.equal(mediaState({ ...player, active: { ...track, titleFromFile: true } }).title, '')
assert.equal(
  mediaState({ ...player, active: { ...track, titleFromFile: false, file: 'key' } }).title,
  track.title,
)
for (const state of [
  mediaState(player, { privateMode: true }),
  mediaState({ ...player, privateTrack: true }),
]) {
  assert(state.private)
  assert.equal(state.title, 'Luma')
  assert.equal(state.artist + state.album + state.cover, '')
}
assert.equal(mediaAction(player, 'play'), false)
assert.equal(mediaAction(player, 'pause'), true)
assert.equal(mediaAction({ ...player, playing: false }, 'pause'), false)
assert.equal(mediaAction({ ...player, playing: false }, 'play'), true)
assert.equal(mediaAction(player, 'next'), true)
assert.equal(mediaAction(player, 'previous'), true)
assert.equal(mediaAction(player, 'seek', 999), true)
assert.equal(mediaAction(player, 'seek', -1), true)
assert.equal(mediaAction(player, 'seek', NaN), false)
assert.equal(mediaAction(player, 'bad'), false)
assert.deepEqual(actions, ['toggle', 'toggle', 1, -1, 202, 0])
assert.equal(mediaText('AC/DC'), 'AC/DC')
for (const input of [
  'C:\\my\\audio.mp3',
  'file:///c:/path',
  'context #1',
  'hidden.wav',
  'me@example.com',
  'https://example.test/?token=bad',
  '/home/me/hidden',
  'Bearer TEST',
  '\\share\\secret',
  'ＴＥＳＴ／path',
]) {
  assert.equal(mediaText(input), '')
}
assert.equal(mediaCover(cover), cover)
assert.equal(discordCoverEnabled({}), true)
assert.equal(discordCoverEnabled({ discordCover: true }), true)
for (const value of [false, null, 'false', 0]) assert.equal(discordCoverEnabled({ discordCover: value }), false)
assert.equal(mediaCover(cover.replace('yandex.net', 'yandex.ru')), cover)
assert.equal(mediaCover(cover.replace('avatars.', 'avatars.mds.')), cover)
assert.equal(mediaCover(cover.replace('400x400', '%%')), cover)
const mirror = cover.replace('avatars.', 'music-avatars.music.')
assert.equal(mediaCover(mirror), cover)
assert.equal(mediaCover(mirror.replace('400x400', '%%')), cover)
assert.equal(mediaCover(mirror.replace('400x400', '100x100')), cover.replace('400x400', '100x100'))
const mirrored = { ...player, active: { ...track, cover: mirror } }
assert.equal(mediaState(mirrored).cover, cover)
assert.equal(mediaState(mirrored, { privateMode: true }).cover, '')
for (const input of [
  mirror.replace('https:', 'http:'),
  mirror.replace('https://', 'https://name@'),
  mirror.replace('.net/', '.net.other/'),
  mirror.replace('.net/', '.net:443/'),
  mirror.replace('.net/', '.net@other/'),
  mirror.replace('music-avatars', 'music-avatarſ'),
  mirror.replace('get-music-content', 'get-yapic'),
  mirror.replace('a.1', '%2e%2e'),
  mirror + '?key=test',
  mirror + '#extra',
  cover + '?id=3',
  cover + '#hash',
  cover.replace('net/', 'net.test/'),
  cover.replace('avatars.', 'other.'),
  cover.replace('avatars.', 'avatars.mds.test.'),
  cover.replace('a.1', '%2e%2e'),
  cover.replace('a.1', '.'),
  cover.replace('a.1', 'a.1/private'),
  cover.replace('400x400', '%%?token=hidden'),
  cover + '\n',
  cover.replace('a.1', '..'),
  cover.replace('https', 'http'),
  'nm://app/files/a',
])
  assert.equal(mediaCover(input), '')
console.log('PASS sanitized media state, privacy, native action guards and seek bounds')

const now = Date.now()
const period = reportPeriod(now)
let clock = 0
const intervals = new Map()
const local = createListening(
  ({ listening }) => {
    for (const [id, interval] of Object.entries(listening)) intervals.set(id, interval)
  },
  () => clock,
)
local.begin('synthetic', 'file')
clock += 6000
local.pause()
clock += 300000 // skipped media time and paused wall time must not earn a listen
local.resume()
clock += 9000
local.save()
const played = [...intervals.values()].reduce((total, item) => total + item.played, 0)
assert.equal(played, 15000)
const at = now - 900000
const fixtures = [
  ['good', 104000, { title: 'Comma, "quotes"' }],
  ['long', 240000, { seconds: 900 }],
  ['partial', 103999, {}],
  ['longPartial', 239999, { seconds: 901 }],
  ['jump', played, {}],
  ['short', 30000, { seconds: 30 }],
  ['legacy', 120000, { seconds: undefined }],
  ['private', 104000, { private: true }],
  ['failed', 104000, { failed: true }],
  ['filename', 104000, { titleFromFile: true }],
  ['path', 104000, { title: 'C:\\private.wav' }],
  ['formula', 104000, { title: '+194' }],
  ['other', 104000, { artist: 'Локальный файл' }],
  ['mismatch', 104000, { at: at - 9999 }],
  ['old', 104000, { at: period.from - 1 }],
]
const journal = fixtures.map(([id, , patch]) => ({ ...track, at, eventId: id, ...patch }))
const summary = { events: fixtures.map(([id, ms]) => ({ id, at: id === 'old' ? period.from - 1 : at, ms })) }
journal.push(journal[0], { ...track, at })
summary.events.push(summary.events[0], summary.events[2], null)
const last = listenReport('lastfm', journal, summary, period)
assert.deepEqual(
  last.items.map((t) => t.id),
  ['good', 'long'],
)
const csv = reportDocument(last)
assert(csv.includes('"AC/DC","Comma, ""quotes""",' + Math.floor(at / 1000)))
assert(!csv.includes('https') && !csv.includes('good') && !csv.includes('+194'))
assert.equal(listenReport('lastfm', journal, summary, period).items.length, 2)
const saved = receipt(journal, last)
assert.equal(listenReport('lastfm', saved, summary, period).items.length, 0)
const listens = listenReport('listenbrainz', saved, summary, period)
assert.equal(listens.items.length, 3)
const text = reportDocument(listens)
assert(!text.includes('good') && !text.includes('opaque') && !text.includes('https'))
const data = JSON.parse(text)
assert.equal(data.listen_type, 'import')
assert.equal(data.payload[1].track_metadata.additional_info.duration_ms, 900000)
assert.equal(data.payload[0].listened_at, Math.floor(at / 1000))
assert.equal(listenReport('listenbrainz', receipt(saved, listens), summary, period).items.length, 0)
assert.throws(() => listenReport('spotify', journal, summary, period))
const many = Array.from({ length: 12000 }, (_, i) => ({
  ...journal[0],
  title: '🟢'.repeat(180),
  artist: '🟠'.repeat(180),
  eventId: String(i),
  at: at - i * 1000,
}))
const detail = { events: many.map((row) => ({ id: row.eventId, at: row.at, ms: 200000 })) }
for (const kind of ['lastfm', 'listenbrainz']) {
  const first = listenReport(kind, many, detail, period)
  assert(first.more)
  assert.equal(first.items.length, 1000)
  assert(Buffer.byteLength(reportDocument(first)) <= 2 * 1024 * 1024)
  const second = listenReport(kind, receipt(many, first), detail, period)
  assert(first.items.at(-1).at < second.items[0].at)
}
console.log(
  'PASS measured time only, no duplicate receipts, privacy and two bounded file formats over 12k events',
)

const sent = []
const rpc = presence(() => {
  const pipe = new EventEmitter()
  pipe.destroy = () => queueMicrotask(() => pipe.emit('close'))
  pipe.write = (buf) => {
    const command = JSON.parse(buf.subarray(8))
    if (command.args) sent.push(command.args.activity)
    const reply = Buffer.from(JSON.stringify(command.args ? { cmd: 'SET_ACTIVITY' } : { evt: 'READY' }))
    const header = Buffer.alloc(8)
    header.writeUInt32LE(1)
    header.writeUInt32LE(reply.length, 4)
    queueMicrotask(() => pipe.emit('data', Buffer.concat([header, reply])))
  }
  queueMicrotask(() => pipe.emit('connect'))
  return pipe
})
const app = '123456789012345678'
await rpc.publish(app, { ...track, end: 100 })
assert.deepEqual(sent[0], {
  type: 2,
  details: track.title,
  state: 'AC/DC',
  assets: { large_image: cover, large_text: track.title },
  timestamps: { end: 100 },
})
await rpc.publish(app, { title: track.title, artist: 'C:\\private', cover: cover + '?secret', end: 90 })
assert.deepEqual(sent[1], { type: 2, details: track.title, timestamps: { end: 90 } })
await rpc.publish(app, { ...track, private: true })
await rpc.publish(app, { ...track, titleFromFile: true })
await rpc.publish(app, null)
assert.deepEqual(sent.slice(-3), [null, null, null])
await rpc.publish(null)
const delayed = new EventEmitter()
const commands = []
delayed.destroy = () => {}
delayed.write = (bytes) => commands.push(JSON.parse(bytes.subarray(8)))
const reply = (value) => {
  const body = Buffer.from(JSON.stringify(value))
  const header = Buffer.alloc(8)
  header.writeUInt32LE(1)
  header.writeUInt32LE(body.length, 4)
  delayed.emit('data', Buffer.concat([header, body]))
}
const stalled = presence(() => delayed)
const abandoned = stalled.publish(app, track)
const duringHandshake = stalled.publish(app, null)
await abandoned
delayed.emit('connect')
reply({ evt: 'READY' })
assert.equal(commands.at(-1).args.activity, null)
const oldNonce = commands.at(-1).nonce
let acknowledged = false
const playing = stalled.publish(app, { ...track, artist: '' }).then(() => {
  acknowledged = true
})
await duringHandshake
reply({ cmd: 'SET_ACTIVITY', nonce: oldNonce })
reply({ evt: 'ERROR', nonce: oldNonce })
await new Promise((resolve) => setImmediate(resolve))
assert.equal(acknowledged, false)
reply({ cmd: 'SET_ACTIVITY', nonce: commands.at(-1).nonce })
await playing
assert.equal(acknowledged, true)
const revoked = stalled.publish(app, track)
stalled.close()
await assert.rejects(revoked)
console.log('PASS simulated Discord pipe, optional cover and artist, clearing private or paused activity')
await import('./check-discord.mjs')

function read(url, headers = {}, method = 'GET') {
  assert.equal(new URL(url).hostname, '127.0.0.1')
  return new Promise((resolve, reject) => {
    const req = request(url, { agent: false, headers, method }, (res) => {
      let text = ''
      res.setEncoding('utf8')
      res.on('data', (chunk) => {
        text += chunk
      })
      res.on('end', () => resolve({ code: res.statusCode, text, headers: res.headers }))
    })
    req.on('error', reject)
    req.setTimeout(3000, () => req.destroy(Error('timeout')))
    req.end()
  })
}
const obs = obsSource(() => clock)
const owner = randomUUID()
const alien = randomUUID()
assert.equal(obs.update(owner, 1, mediaState(player)), false)
assert.equal(obs.stop(), false)
await assert.rejects(obs.start('invalid'))
try {
  const pending = obs.start(owner)
  obs.stop(owner)
  await assert.rejects(pending)
  const { url, json } = await obs.start(owner)
  const root = new URL(url)
  assert.match(root.pathname, /^\/[A-Za-z0-9_-]{43}\/$/)
  const html = await read(url)
  assert.equal(html.code, 200)
  assert(html.headers['content-security-policy'].includes("default-src 'none'"))
  assert(!html.text.includes(root.pathname) && !html.text.includes('innerHTML'))
  assert.equal(html.headers['cache-control'], 'no-store')
  assert.equal(html.headers['referrer-policy'], 'no-referrer')
  assert.equal(html.headers['access-control-allow-origin'], undefined)
  const snapshot = async () => JSON.parse((await read(json, { origin: root.origin })).text)
  assert.deepEqual(await snapshot(), { status: 'stopped' })
  assert.equal((await read(json, { origin: 'https://example.test' })).code, 403)
  assert.equal((await read(json, { origin: 'null' })).code, 403)
  assert.equal((await read(json, { host: 'localhost:' + root.port })).code, 403)
  assert.equal((await read(json, { 'sec-fetch-site': 'cross-site' })).code, 403)
  assert.equal((await read(json, {}, 'POST')).code, 405)
  assert.equal((await read(json, {}, 'OPTIONS')).code, 405)
  assert.equal((await read(root.origin + '/now.json')).code, 404)
  assert.equal((await read(json + '?bypass=1')).code, 404)
  assert.equal(obs.stop(alien), false)
  assert.equal(obs.update(alien, 3, mediaState(player)), false)
  obs.update(owner, 3, mediaState(player))
  clock += 1000
  assert.deepEqual(await snapshot(), {
    status: 'playing',
    title: track.title,
    artist: track.artist,
    duration: 202,
    position: 201.1,
  })
  obs.update(owner, 5, null)
  obs.update(owner, 4, mediaState(player))
  assert.deepEqual(await snapshot(), { status: 'stopped' })
  obs.update(owner, 6, mediaState(player, { privateMode: true }))
  assert.deepEqual(await snapshot(), { status: 'stopped' })
  obs.update(owner, 7, { ...mediaState(player), title: 'local.mp3' })
  assert.deepEqual(await snapshot(), { status: 'stopped' })
  obs.update(owner, 8, { ...mediaState(player), position: 0 })
  clock += 15001
  assert.deepEqual(await snapshot(), { status: 'stopped' })
  obs.stop(owner)
  await assert.rejects(read(json))
  const second = await obs.start(alien)
  assert.notEqual(new URL(second.url).pathname, root.pathname)
  assert.equal((await read(new URL(second.url).origin + root.pathname)).code, 404)
  assert.equal(obs.update(owner, 200, mediaState(player)), false)
} finally {
  obs.stop()
}
console.log(
  'PASS local OBS read-only source, start/stop races, Host/Origin checks, stale data and address rotation',
)
