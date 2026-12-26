import assert from 'node:assert/strict'
import { test } from 'node:test'
import { join } from 'node:path'
import { randomBytes } from 'node:crypto'
import { Writable } from 'node:stream'
import { readFile, writeFile } from 'node:fs/promises'
import { createPersonalCloud } from '../desktop/cloud-client.mjs'
import { silence, testCloud } from '../cloud/test-helpers.mjs'
import { digest } from '../cloud/store.mjs'
import { MiB } from '../cloud/input.mjs'

async function setup(t) {
  const app = await testCloud()
  t.after(() => app.close())

  // Model only the OS secret-store contract. The file receives an opaque reference.
  const secrets = new Map()
  const safeStorage = {
    encryptString(value) {
      const ref = randomBytes(32)
      secrets.set(ref.toString('hex'), value)
      return ref
    },
    decryptString(bytes) {
      const value = secrets.get(bytes.toString('hex'))
      assert(value)
      return value
    },
  }
  function device(name, uid = '123', intercept = fetch) {
    const data = join(app.dir, 'client-' + name)
    const files = {}
    const client = createPersonalCloud({
      base: app.base,
      data,
      files,
      safeStorage,
      account: () => ({ uid }),
      fetchImpl: async (url, options) => {
        assert(url.startsWith(app.base + '/'))
        assert.equal(options.redirect, 'error')
        if (url.endsWith('/auth/start')) assert(!options.headers.Authorization)
        return intercept(url, options)
      },
    })
    const run = (op, args = {}, context = {}) => client.request({ uid, ...context }, { op, ...args })
    async function login() {
      const start = await run('start', { name })
      assert.match(start.userCode, /^\d{6}$/)
      assert.equal((await run('poll')).state, 'pending')
      await app.authorize(start.url, start.userCode, uid)
      const pending = await run('poll')
      assert(['invite', 'confirm'].includes(pending.state))
      const invite = pending.state === 'invite' ? app.store.invite({ bound: uid }).code : undefined
      assert.deepEqual(await run('poll', { confirm: true, invite }), { state: 'ready' })
      const info = await run('info')
      assert.equal(info.account.id, uid)
      return info.deviceId
    }
    return { client, files, data, run, login }
  }
  return { app, device, secrets }
}

test('ПК проверяет Яндекс ID до расходования приглашения и сохраняет сеанс отдельно для каждого профиля', async (t) => {
  const { app, device, secrets } = await setup(t)
  const pc = device('a')
  const mismatch = await pc.run('start')
  await app.authorize(mismatch.url, mismatch.userCode, '789')
  const invitation = app.store.invite({ bound: '789' })
  await assert.rejects(pc.run('poll', { confirm: true, invite: invitation.code }), /аккаунт/)
  assert.equal(app.store.stmt('SELECT used FROM invites WHERE id=?').get(invitation.id).used, null)
  assert.equal((await pc.run('status')).connected, false)
  const id = await pc.login()
  const disk = await readFile(join(pc.data, 'cloud-v1', '123', 'session.bin'))
  assert(secrets.has(disk.toString('hex')))
  assert(!disk.includes('token'))
  const restarted = device('a')
  assert.equal((await restarted.run('info')).deviceId, id)
  const other = device('a', '789')
  assert.equal((await other.run('status')).connected, false)
  await assert.rejects(other.run('info'))
  await other.login()
  await assert.rejects(other.run('revoke', { id }))
  await assert.rejects(other.run('info', {}, { uid: '123' }))
  assert.equal((await restarted.run('info')).deviceId, id)
  assert.deepEqual(await restarted.run('revoke', { id }), { self: true })
  assert.equal((await pc.run('status')).connected, false)
  assert.equal((await other.run('status')).connected, true)
})

test('Два ПК синхронизируют плейлист и позицию с проверкой версии, восстанавливают копию и отзывают команды', async (t) => {
  const { device } = await setup(t)
  const a = device('a'),
    b = device('b'),
    other = device('c', '456')
  const aId = await a.login(),
    bId = await b.login()
  await other.login()
  const track = { id: '21', artist: 'Артист', title: 'Пример', seconds: 120 }
  const data = {
    queue: [track, track],
    playlists: [{ id: 'p', title: 'Мой список', tracks: [track] }],
    position: 1,
    time: 90,
  }
  const state = await a.run('save', { revision: 0, data })
  assert.deepEqual(await b.run('state'), state)
  assert.equal(state.revision, 1)
  await assert.rejects(b.run('save', { revision: 0, data: { ...data, time: 5 } }), /другом устройстве/)
  assert.equal((await other.run('state')).revision, 0)
  const snap = await b.run('backup')
  assert.equal((await a.run('copies')).backups[0].id, snap.id)
  await assert.rejects(other.run('restore', { id: snap.id, revision: 0 }))
  await a.run('save', { revision: 1, data: { ...data, time: 60 } })
  const restored = await b.run('restore', { id: snap.id, revision: 2 })
  assert.equal(restored.revision, 3)
  assert.deepEqual(restored.data, data)
  await assert.rejects(other.run('deleteCopy', { id: snap.id }))
  assert((await a.run('deleteCopy', { id: snap.id })).ok)
  assert.equal((await b.run('copies')).backups[0].id, restored.before.id)
  await assert.rejects(other.run('command', { id: bId, action: 'next' }))
  await a.run('command', { id: bId, action: 'play' })
  assert.equal((await b.run('commands')).commands[0].action, 'play')
  assert.deepEqual((await b.run('commands')).commands, [])
  await a.run('command', { id: bId, action: 'pause' })
  assert.deepEqual(await b.run('revoke', { id: aId }), { self: false })
  assert.deepEqual((await b.run('commands')).commands, [])
  await assert.rejects(a.run('state'))
  assert.equal((await a.run('status')).connected, false)
})

test('Передачи возобновляются после перезапуска, чужой профиль не получает локальные и облачные файлы', async (t) => {
  const { app, device } = await setup(t)
  const audio = silence(4 * MiB + 12000)
  const id = digest(audio)
  const source = { key: 'local1', path: join(app.dir, 'fixture.wav') }
  await writeFile(source.path, audio)
  const offsets = []
  const a = device('a', '123', async (url, opts) => {
    if (opts.method === 'PATCH') {
      offsets.push(Number(opts.headers['Upload-Offset']))
      if (offsets.length === 2) throw Error('test interruption')
    }
    return fetch(url, opts)
  })
  a.files[source.key] = source.path
  await a.login()
  const item = { key: source.key, title: 'Тишина', artist: 'Тест', seconds: 47, digest: id }
  await assert.rejects(a.run('upload', item))
  await assert.rejects(a.run('upload', item, { source: { ...source, path: join(app.dir, 'different.wav') } }))
  await assert.rejects(a.run('upload', item, { source }), /test interruption/)
  assert.deepEqual(offsets, [0, 4 * MiB])
  assert.deepEqual((await a.run('files')).files, [])
  const resumed = device('a', '123', async (url, opts) => {
    if (opts.method === 'PATCH') offsets.push(Number(opts.headers['Upload-Offset']))
    return fetch(url, opts)
  })
  resumed.files[source.key] = source.path
  assert.deepEqual(await resumed.run('upload', item, { source }), { id })
  assert.deepEqual(offsets, [0, 4 * MiB, 4 * MiB])
  const [file] = (await resumed.run('files')).files
  assert.equal(file.id, id)
  const chunks = []
  const player = new Writable({
    write(chunk, _, done) {
      chunks.push(chunk)
      done()
    },
  })
  player.writeHead = (status, headers) => {
    assert.equal(status, 206)
    assert.equal(headers['content-range'], 'bytes 8-11/' + audio.length)
    assert.equal(headers['content-type'], 'audio/wav')
    assert(!headers.authorization)
  }
  const request = { method: 'GET', headers: { range: 'bytes=8-11' } }
  assert.equal(await resumed.client.media('cloud-' + id, request, player), true)
  assert.equal(Buffer.concat(chunks).toString(), 'WAVE')

  const b = device('b', '123', async (url, opts) => {
    const response = await fetch(url, opts)
    if (!url.endsWith('/files/' + id)) return response
    const bytes = Buffer.from(await response.arrayBuffer())
    return new Response(bytes.subarray(0, 12000), { headers: response.headers })
  })
  await b.login()
  await b.run('files')
  await assert.rejects(b.run('download', file), /прервана/)
  assert.deepEqual((await b.run('status')).local, [])
  let ranged = false
  const cont = device('b', '123', async (url, opts) => {
    if (url.endsWith('/files/' + id)) {
      assert.equal(opts.headers.Range, 'bytes=12000-')
      ranged = true
    }
    return fetch(url, opts)
  })
  assert.deepEqual(await cont.run('download', file), { id })
  assert(ranged)
  const offline = device('b', '123', async () => {
    throw Error('offline')
  })
  assert.deepEqual((await offline.run('status')).local, [id])
  assert.deepEqual((await offline.run('status')).cached, [file])
  const cached = await offline.client.media('cloud-' + id)
  assert.equal(digest(await readFile(cached)), id)
  const other = device('b', '456')
  await other.login()
  assert.deepEqual((await other.run('status')).local, [])
  assert.deepEqual((await other.run('files')).files, [])
  await assert.rejects(other.run('download', file))
  await other.run('remove', { id })
  assert.deepEqual((await offline.run('status')).local, [id])
  await offline.run('remove', { id })
  assert.deepEqual((await offline.run('status')).local, [])
  assert.equal((await resumed.run('files')).files.length, 1)
  await assert.rejects(other.run('archive', { id }))
  assert((await resumed.run('archive', { id })).ok)
  assert.deepEqual((await resumed.run('files')).files, [])
  assert.equal(digest(await readFile(source.path)), id)
})
