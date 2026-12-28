import assert from 'node:assert/strict'
import { migrateLibrary } from '../src/migrate.mjs'
import { formatLabel, flacFormat, bestAudio, inspectFlac } from '../desktop/quality.mjs'
import { catalogPreview, exportPlaylist } from '../desktop/export.mjs'
const one = { id: '42' },
  two = { id: '65' },
  old = { id: 'sp-1', spotify: true, cover: 'https://i.scdn.co/image/test' }
const custom = { ...old, file: '123' }
const values = {
  queue: [old, one, old, two],
  position: 3,
  likes: [old, two],
  edits: { [old.id]: custom },
  lists: [{ cover: old.cover, tracks: [old, custom, two] }],
  history: [one, old],
  settings: { rate: 1.5, spotifySource: 'desktop' },
  service: 'Spotify',
}
const storage = {
  getItem: (k) => JSON.stringify(values[k] ?? null),
  setItem: (k, v) => (values[k] = JSON.parse(v)),
  removeItem: (k) => delete values[k],
}
assert(migrateLibrary(storage))
assert.deepEqual(values.queue, [one, two])
assert.equal(values.position, 1)
assert.equal(values.files[0].id, 'local-123')
assert.deepEqual(values.history, [one])
assert.deepEqual(values.likes, [two])
assert.equal(values.lists[0].tracks.length, 2)
assert.deepEqual(values.settings, { rate: 1.5 })
assert.doesNotMatch(JSON.stringify(values), /spotify|scdn\.co|sp-1/i)
migrateLibrary(storage)
assert.equal(values.position, 1)
console.log('PASS profile migration, mixed lists, queue position, local replacements')

const sample = Buffer.alloc(64)
sample.write('ftyp', 4)
sample.write('dfLa', 12)
sample.writeUIntBE(34, 21, 3)
sample.writeUInt32BE(96000 * 4096 + 23 * 16, 34)
assert.match(flacFormat(sample), /Hi-Res · 24 бит · 96 кГц/)
assert.equal(flacFormat(sample.subarray(0, 30)), undefined)
let label
const body = new ReadableStream({
  start(c) {
    c.enqueue(sample.subarray(0, 16))
    c.enqueue(sample.subarray(16))
    c.close()
  },
})
assert.deepEqual(
  Buffer.from(await new Response(inspectFlac(body, (value) => (label = value))).arrayBuffer()),
  sample,
)
assert.match(label, /Hi-Res/)
assert.doesNotMatch(
  formatLabel({ codec: 'FLAC', lossless: true, bitsPerSample: 16, sampleRate: 44100 }),
  /Hi-Res/,
)
const check = (info) =>
  bestAudio(
    {
      tracksFileInfo: async () => ({
        downloadInfo: { transport: 'raw', quality: 'lossless', urls: ['https://example.invalid'], ...info },
      }),
    },
    '42',
  )
assert.equal((await check({ codec: 'mp3', bitrate: 320 })).tag, 'MP3 · 320 кбит/с')
assert.equal((await check({ codec: 'aac-mp4', bitrate: 256 })).tag, 'AAC · 256 кбит/с')
assert.equal((await check({ codec: 'flac-mp4', isLossless: true })).tag, 'FLAC · Lossless')
assert.equal(await check({ transport: 'other', isLossless: true }), null)
console.log('PASS stream quality, FLAC header across chunks, fallback, Hi-Res')

let calls = 0, created = 0
const client = {
  accountUid: 42,
  baseUrl: 'https://example.invalid',
  usersPlaylistsCreate: async (title, visibility) => {
    assert.equal(visibility, 'private')
    created++
    return { kind: 3 }
  },
  usersPlaylists: async () => ({ revision: 1, tracks: [] }),
  request: {
    post: async (url, { revision, diff }) => {
      assert.equal(revision, 1 + calls)
      const [insert] = JSON.parse(diff)
      assert.equal(insert.at, calls * 200)
      assert.equal(insert.tracks.length, calls ? 3 : 200)
      calls++
      return { revision: revision + 1 }
    },
  },
}
const rows = Array.from({ length: 203 }, (_, i) => ({ id: String(i + 1), albumId: 8 }))
const source = [...rows, { file: 'missing' }]
const context = { uid: '42', keys: ['missing'] }
const send = (items, owner = context, current = () => true) =>
  exportPlaylist(client, 'QA', items, {}, () => {}, owner, current)
await assert.rejects(send(rows, null), /Яндекс/)
await assert.rejects(send(rows, { ...context, uid: '43' }), /Яндекс/)
await assert.rejects(send(source), /изменился/)
await assert.rejects(send(rows, context, () => false), /изменился/)
assert.equal(created, 0)
// The preview now reports omissions before creating the private playlist.
const plan = await catalogPreview(client, source, {}, context)
assert.deepEqual(plan.excluded, { missing: 1 })
const approved = plan.ready.map((index) => source[index])
assert.deepEqual(approved, rows)
const result = await send(approved)
assert.deepEqual(result, { added: 203, skipped: 0 })
assert.equal(source.length - result.added, 1)
assert.equal(created, 1)
assert.equal(calls, 2)
client.request.post = async () => {
  throw Error()
}
await assert.rejects(
  send(rows),
  /прервалась/,
)
console.log('PASS private export, batching, skipped files, partial failure')
