import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { mkdtempSync, mkdirSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { Socket } from 'node:net'
import { basename, dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseState } from '../cloud/input.mjs'
import { createPersonalCloud } from '../desktop/cloud-client.mjs'

const fail = () => {
  throw Error('External network disabled for cloud tests')
}
const previousFetch = globalThis.fetch
const previousConnect = Socket.prototype.connect
const parent = realpathSync(dirname(fileURLToPath(import.meta.url)))
const data = mkdtempSync(join(parent, 'cloud180-'))
globalThis.fetch = fail
Socket.prototype.connect = fail
try {
  const uid = '170'
  const deviceId = 'a'.repeat(32)
  const base = 'https://test.invalid/api/v1'
  const keyDir = join(data, 'cloud-v1', uid)
  mkdirSync(keyDir, { recursive: true })
  const safeStorage = {
    encryptString: (value) => Buffer.from(value),
    decryptString: (value) => value.toString('utf8'),
  }
  const register = (id) =>
    writeFileSync(
      join(keyDir, 'session.bin'),
      safeStorage.encryptString(JSON.stringify({ uid, base, deviceId: id, token: 'fixture' })),
    )
  register(deviceId)
  const bytes = Buffer.alloc(1024)
  const digest = createHash('sha256').update(bytes).digest('hex')
  const available = new Set([digest])
  const file = join(data, 'fixture.wav')
  writeFileSync(file, bytes)
  let current = uid,
    actions = [],
    intercept,
    conflicts = 0,
    dropReply = false
  let state = {
    revision: 3,
    data: {
      playlists: [],
      queue: [{ id: '1', title: 'Synthetic', artist: '', seconds: 20 }],
      position: 0,
      time: 7.25,
    },
  }
  const track = { id: '2', title: 'Test', artist: 'Artist', seconds: 5 }
  const remote = { id: 'same', title: 'Both', tracks: [track] }
  const item = {
    ...track,
    id: 'local-private',
    file: 'mine',
    digest,
    lyrics: 'fixture-lyrics',
    cover: 'unshared',
    path: file,
  }
  const context = {
    uid,
    owned: [['mine', digest]],
    playlists: [
      { id: 'same', title: 'Both', tracks: [item, track, item] },
      { id: 'foreign', title: 'Do not send', tracks: [track, { ...item, file: 'foreign' }] },
      { id: 'missing', title: 'Do not send', tracks: [{ ...item, digest: 'f'.repeat(64) }] },
      { id: 'shared', title: 'Do not send', shared: true, tracks: [track] },
      { id: 'invalid', title: 'Do not send', tracks: [{ ...track, id: 'C:\\test' }] },
    ],
  }
  const response = (value, status = 200) => Response.json(value, { status })
  const fetchImpl = async (url, opts) => {
    assert.ok(url.startsWith(base + '/'))
    opts.signal.throwIfAborted()
    const op = opts.method + ' ' + url.slice(base.length)
    actions.push(op)
    const replacement = await intercept?.(op, opts)
    if (replacement) return replacement
    if (op === 'GET /me') return response({ account: { id: uid }, deviceId })
    if (op === 'GET /files') return response({ files: [{ id: digest }] })
    if (op === 'GET /state') return response(state)
    if (op === 'PUT /state') {
      const proposed = JSON.parse(opts.body)
      assert.equal(proposed.revision, state.revision)
      assert.doesNotMatch(
        opts.body,
        /fixture-lyrics|unshared|local-private|Do not send|fixture\.wav|mine|foreign/,
      )
      if (conflicts > 0) {
        conflicts--
        state.revision++
        state.data.time = 12.5
        if (!state.data.playlists.length) state.data.playlists.push(remote)
        return response({ error: 'conflict' }, 409)
      }
      state = { revision: state.revision + 1, data: JSON.parse(parseState(proposed.data, available)) }
      if (dropReply) throw Error('lost acknowledgement')
      return response(state)
    }
    if (op === 'POST /uploads') {
      assert.equal(JSON.parse(opts.body).id, digest)
      return response({ complete: false, offset: 512 })
    }
    if (op === 'PATCH /uploads/' + digest) {
      assert.equal(opts.headers['Upload-Offset'], '512')
      assert.equal(opts.body.length, 512)
      return response({ complete: true, offset: 1024 })
    }
    assert.fail(op)
  }
  const open = () =>
    createPersonalCloud({
      data,
      account: () => ({ uid: current }),
      base,
      safeStorage,
      files: { mine: file },
      fetchImpl,
    })
  let client = open()
  const run = (op, params = {}, ctx = context) => client.request(ctx, { op, deviceId, ...params })
  const sync = () => run('syncPlaylists')
  assert.equal((await run('status')).playlistEnabled, false)
  await assert.rejects(sync)
  await assert.rejects(run('playlistConsent', { enabled: true, deviceId: 'b'.repeat(32) }))
  assert.deepEqual(actions, [])
  await run('playlistConsent', { enabled: true })
  client = open()
  assert.equal((await run('status')).playlistEnabled, true)

  conflicts = 1
  const result = await sync()
  assert.equal(actions.filter((a) => a === 'PUT /state').length, 2)
  assert.equal(result.sent, 1)
  assert.equal(result.conflicts, 1)
  assert.equal(result.skipped, 3)
  assert.equal(result.incoming.length, 1)
  assert.equal(result.incoming[0].title, 'Both · из облака')
  assert.equal(state.data.time, 12.5)
  assert.equal(state.data.queue[0].title, 'Synthetic')
  assert.deepEqual(state.data.playlists[0], remote)
  assert.equal(state.data.playlists.length, 2)
  const copy = state.data.playlists[1]
  assert.notEqual(copy.id, 'same')
  assert.deepEqual(
    copy.tracks.map((t) => t.fileId),
    [digest, undefined, digest],
  )
  actions = []
  // Reopen before local persistence. An unacknowledged import must be offered again.
  client = open()
  assert.deepEqual((await sync()).incoming, result.incoming)
  context.playlists.push(...result.incoming)
  assert.deepEqual((await sync()).incoming, [])
  context.playlists.pop()
  assert.deepEqual((await sync()).incoming, [])
  assert.ok(!actions.includes('PUT /state'))

  // A full PUT completed on the server but the connection broke before the reply.
  context.playlists.push({ id: 'v2', title: 'Version 2', tracks: [track] })
  dropReply = true
  await assert.rejects(sync, /lost acknowledgement/)
  dropReply = false
  assert.equal((await sync()).sent, 0)
  assert.equal(state.data.playlists.filter((l) => l.id === 'v2').length, 1)
  context.playlists.push({ id: 'v3', title: 'Version 3', tracks: [track] })
  conflicts = 2
  actions = []
  await assert.rejects(sync)
  assert.equal(actions.filter((a) => a === 'PUT /state').length, 2)
  actions = []
  intercept = (op) => (op === 'GET /state' ? response({ revision: 2, data: { queue: [] } }) : null)
  await assert.rejects(sync)
  intercept = (op) => (op === 'GET /me' ? response({ account: { id: '999' }, deviceId }) : null)
  await assert.rejects(sync)
  intercept = (op) => {
    if (op === 'GET /files') current = '999'
  }
  await assert.rejects(sync)
  current = uid
  intercept = async (op) => {
    if (op === 'GET /state') await run('cancel')
  }
  await assert.rejects(sync)
  intercept = async (op) => {
    if (op === 'GET /files') await run('playlistConsent', { enabled: false })
  }
  await assert.rejects(sync)
  intercept = null
  await assert.rejects(sync)
  assert.ok(!actions.includes('PUT /state'))
  assert.equal((await run('status')).playlistEnabled, false)
  await run('playlistConsent', { enabled: true })
  register('b'.repeat(32))
  assert.equal((await run('status')).playlistEnabled, false)
  await assert.rejects(sync)
  register(deviceId)
  actions = []
  const upload = { key: 'mine', digest, title: 'Test', artist: '', seconds: 0 }
  await assert.rejects(run('upload', upload, { uid, source: { key: 'foreign', path: file } }))
  const own = { uid, source: { key: 'mine', path: file } }
  await assert.rejects(run('upload', { ...upload, digest: 'e'.repeat(64) }, own))
  assert.deepEqual(actions, [])
  assert.deepEqual(await run('upload', upload, own), { id: digest })
  assert.deepEqual(actions, ['POST /uploads', 'PATCH /uploads/' + digest])
  intercept = () => response({ error: 'unauthorized' }, 401)
  await assert.rejects(sync)
  assert.equal((await run('status')).connected, false)
  console.log(
    'Cloud 1.8: consent, ownership, additive versions, CAS, retry, cancellation, partial transfers OK',
  )
} finally {
  globalThis.fetch = previousFetch
  Socket.prototype.connect = previousConnect
  const actual = realpathSync(data)
  assert.equal(dirname(actual), parent)
  assert.match(basename(actual), /^cloud180-[a-zA-Z0-9]{6}$/)
  rmSync(actual, { recursive: true })
}
