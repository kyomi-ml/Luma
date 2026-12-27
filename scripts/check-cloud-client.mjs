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

async function setup(t, usePlatformStorage = false) {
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
  if (usePlatformStorage && process.platform === 'win32') {
    const { Dpapi } = await import('@primno/dpapi')
    safeStorage.encryptString = (value) => Buffer.from(Dpapi.protectData(Buffer.from(value), null, 'CurrentUser'))
    safeStorage.decryptString = (bytes) => Buffer.from(Dpapi.unprotectData(bytes, null, 'CurrentUser')).toString()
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

test('Передача очереди на двух ПК требует согласия, сохраняет повторы и останавливается при конфликте или отзыве', async (t) => {
  const { app, device } = await setup(t, true)
  let compete, writes = 0, requests = 0
  const a = device('desk', '123', async (url, opts) => {
    requests++
    if (url.endsWith('/state') && opts.method === 'PUT') {
      writes++
      assert.doesNotMatch(opts.body, /do-not-export|private-path|private-local-id|fileKey/)
      if (compete) await compete()
    }
    return fetch(url, opts)
  })
  const b = device('laptop')
  const desk = await a.login()
  const laptop = await b.login()
  const audio = silence()
  const id = digest(audio)
  const source = { key: 'fileKey', path: join(app.dir, 'private-path.wav') }
  await writeFile(source.path, audio)
  a.files[source.key] = source.path
  const local = { id: 'private-local-id', title: 'Sample', seconds: 1, file: source.key, digest: id }
  const catalog = { id: '21', title: 'Catalog', seconds: 250, lyrics: 'do-not-export' }
  const seed = { playlists: [{ id: 'p', title: 'List', tracks: [] }], queue: [] }
  await a.run('save', { revision: 0, data: seed })
  const ctx = {
    queue: [catalog, local, catalog], owned: [[source.key, id]],
    position: 2, resume: { id: catalog.id, time: 87.5 }, privateMode: false,
  }
  const push = (context = ctx, extra = {}) => a.run('syncQueue', { deviceId: desk, ...extra }, context)
  assert.equal((await a.run('status')).queueEnabled, false)
  await assert.rejects(push(), /Включите обмен/)
  await assert.rejects(a.run('queueConsent', { deviceId: laptop, enabled: true }))
  await a.run('queueConsent', { deviceId: desk, enabled: true })
  assert.equal((await device('desk').run('status')).queueEnabled, true)
  assert.equal((await b.run('status')).queueEnabled, false)
  await b.run('queueConsent', { deviceId: laptop, enabled: true })
  assert.equal((await a.run('status')).playlistEnabled, false)
  requests = 0
  await assert.rejects(push({ ...ctx, privateMode: true }), /приватном/)
  await assert.rejects(push({ ...ctx, privateMode: undefined }), /приватном/)
  assert.equal(requests, 0)
  await assert.rejects(push(), /загрузите/)
  await a.run('upload', { key: source.key, title: 'Sample', digest: id }, { source })
  await assert.rejects(push({ ...ctx, owned: [] }), /чужие/)
  await assert.rejects(push({ ...ctx, resume: { id: 'different', time: 3 } }), /позиции/)
  await assert.rejects(push({ ...ctx, tooLarge: true }), /10 000/)
  const sent = await push(ctx, { queue: [{ id: 'forged' }], position: 0, time: 0 })
  assert.equal(sent.status, 'sent')
  assert.equal((await push()).status, 'current')
  assert.equal(writes, 2)
  const first = await b.run('state')
  assert.equal(first.data.time, 87.5)
  assert.equal(first.data.position, 2)
  assert.deepEqual(first.data.playlists, seed.playlists)
  assert.deepEqual(first.data.queue.map((track) => track.id), ['21', 'personal-' + id, '21'])
  const incoming = {
    ...ctx, owned: [], queue: [catalog, { ...local, file: 'cloud-' + id }, catalog],
    resume: { id: catalog.id, time: 93.75 },
  }
  const take = (adopt) => b.run('syncQueue', { deviceId: laptop, adopt }, incoming)
  // An identical queue on a freshly connected device grants no right to
  // overwrite the listening position on its next timer tick.
  const identical = await b.run('syncQueue', { deviceId: laptop }, { ...incoming, resume: ctx.resume })
  assert.equal(identical.status, 'changed')
  assert.equal((await take()).status, 'changed')
  assert.equal((await b.run('state')).revision, first.revision)
  assert.equal((await take(first.revision - 1)).status, 'changed')
  // Both clients have read the same revision. The laptop claims it while
  // the desktop's PUT is in flight. Its progress must survive the race.
  compete = async () => assert.equal((await take(first.revision)).status, 'sent')
  const conflict = await push({ ...ctx, resume: { id: catalog.id, time: 90 } })
  compete = null
  assert.equal(conflict.status, 'changed')
  assert.equal(conflict.snapshot.data.time, 93.7)
  assert.equal(writes, 3)
  assert.equal((await push()).status, 'changed')
  assert.equal(writes, 3)
  const latest = await b.run('state')
  assert.deepEqual(latest, conflict.snapshot)
  assert.deepEqual(latest.data.playlists, seed.playlists)
  // Disabling consent before a pending PUT reaches the server aborts the write.
  compete = () => a.run('queueConsent', { deviceId: desk, enabled: false })
  await assert.rejects(push(ctx, { adopt: latest.revision }))
  compete = null
  assert.equal(writes, 4)
  assert.equal((await a.run('status')).queueEnabled, false)
  assert.deepEqual(await b.run('state'), latest)
  await a.run('queueConsent', { deviceId: desk, enabled: true })
  await b.run('queueConsent', { deviceId: laptop, enabled: false })
  await assert.rejects(take(latest.revision), /Включите обмен/)
  await b.run('revoke', { id: desk })
  await assert.rejects(push())
  assert.equal((await a.run('status')).queueEnabled, false)
  assert.equal((await a.run('status')).connected, false)
  assert.deepEqual(await b.run('state'), latest)
})

test('Принятая очередь продолжает играть при смене трека и правке плейлистов, но уступает новому прослушиванию', async (t) => {
  const { device } = await setup(t)
  let compete
  const sender = device('sender')
  const listener = device('listener', '123', async (url, opts) => {
    if (compete && url.endsWith('/state') && opts.method === 'PUT') {
      const otherWrite = compete
      compete = null
      await otherWrite()
    }
    return fetch(url, opts)
  })
  await sender.login()
  const deviceId = await listener.login()
  await listener.run('queueConsent', { deviceId, enabled: true })
  const track = { id: '21', title: 'Repeat', artist: 'Test', seconds: 120 }
  const queue = [track, track]
  const initial = { playlists: [], queue, position: 0, time: 118 }
  const first = await sender.run('save', { revision: 0, data: initial })
  const choose = (revision) => listener.run('state', { confirmQueue: revision, deviceId })
  const sync = (adopt, time, rows = queue) =>
    listener.run('syncQueue', { deviceId, adopt }, {
      privateMode: false, owned: [], queue: rows, position: 1, resume: { id: track.id, time },
    })
  assert.deepEqual(await choose(first.revision), first)
  // The repeated track advanced to its second occurrence before the first timer.
  const advanced = await sync(first.revision, 3)
  assert.equal(advanced.status, 'sent')
  assert.deepEqual(advanced.snapshot.data, { ...initial, position: 1, time: 3 })

  await listener.run('queueConsent', { deviceId, enabled: false })
  await listener.run('queueConsent', { deviceId, enabled: true })
  const selection = await choose(advanced.snapshot.revision)
  const edit = (snapshot, title) => sender.run('save', {
    revision: snapshot.revision,
    data: { ...snapshot.data, playlists: [{ id: 'p', title, tracks: [] }] },
  })
  const edited = await edit(selection, 'Before the first update')
  const resumed = await sync(selection.revision, 7)
  assert.equal(resumed.status, 'sent')
  assert.deepEqual(resumed.snapshot.data, { ...edited.data, time: 7 })

  // A playlist edit can also land between GET and PUT. Preserve both edits.
  compete = () => edit(resumed.snapshot, 'In flight')
  const merged = await sync(undefined, 9)
  assert.equal(merged.status, 'sent')
  assert.equal(merged.snapshot.data.playlists[0].title, 'In flight')
  assert.equal(merged.snapshot.data.time, 9)

  const accepted = await choose(merged.snapshot.revision)
  const moved = await sender.run('save', {
    revision: accepted.revision,
    data: { ...accepted.data, position: 0, time: 9 },
  })
  assert.equal((await sync(accepted.revision, 12)).status, 'changed')
  assert.deepEqual(await listener.run('state'), moved)
  await choose(moved.revision)
  const wrongRows = [{ ...track, id: '22' }, track]
  assert.equal((await sync(moved.revision, 14, wrongRows)).status, 'changed')
  assert.deepEqual(await listener.run('state'), moved)
  await choose(moved.revision)
  await listener.run('queueConsent', { deviceId, enabled: false })
  await listener.run('queueConsent', { deviceId, enabled: true })
  assert.equal((await sync(moved.revision, 16)).status, 'changed')
  assert.deepEqual(await listener.run('state'), moved)
})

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
