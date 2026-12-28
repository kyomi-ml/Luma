import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { mkdir, mkdtemp, writeFile, readFile, realpath, utimes, rm } from 'node:fs/promises'
import { resolve, dirname, basename, join } from 'node:path'
import { cacheActions, cloudUsage } from '../desktop/cacheCare.mjs'
import { createPersonalCloud } from '../desktop/cloud-client.mjs'
import { catalogPreview, exportPlaylist } from '../desktop/export.mjs'
import {
  offlineInventory,
  offlineIssues,
  offlineSelection,
  reviewUploads,
  uploadPlan,
  quotaMiB,
  followedLists,
} from '../src/offlinePlan.mjs'

const sha = (bytes) => createHash('sha256').update(bytes).digest('hex')
const block = Buffer.alloc(64, 2)
const hash = sha(block)
const uid = '101'
const fakeId = 'f'.repeat(64)
const remote = { id: hash, size: block.length, type: 'audio/wav' }
const local = { id: 'local-a', file: 'a', digest: hash, title: 'Sample' }
const offlineFile = { file: 'cloud-' + hash, id: 'personal-' + hash }
const folders = [local, { ...local, id: 'local-b', file: 'b' }, { file: 'other', id: 'local-other' }]
const lists = [{ id: 'one', tracks: [...folders, offlineFile, { file: 'last' }] }]
const report = offlineIssues(offlineInventory(folders, lists), ['b', 'other', 'last'], [remote], [])
assert.deepEqual(
  report.moved.map((x) => x.file),
  ['b'],
)
assert.deepEqual(
  report.missing.map((x) => x.file),
  ['other', 'last'],
)
assert.deepEqual(report.pending, [remote])
assert.deepEqual(offlineIssues(offlineInventory([], lists), [], [], []).detached, [offlineFile])
assert.deepEqual(offlineIssues(offlineInventory([], lists), [], [], [hash]).detached, [])
const follow = followedLists({ personalList: 'one', personalLists: ['one', 'two', null, 'lost'] })
assert.deepEqual(follow, ['one', 'two', 'lost'])
assert.deepEqual(followedLists({ personalList: '', personalLists: ['two'] }), [])
assert.deepEqual(
  offlineSelection(
    follow,
    [
      { id: 'one', tracks: [{ fileId: hash }, { id: '12' }, { fileId: fakeId }] },
      { id: 'two', tracks: [{ fileId: hash }] },
    ],
    [remote, { id: fakeId, size: 1, localOnly: true }],
  ),
  { rows: [remote], skipped: 2, removed: 1 },
)
assert.equal(quotaMiB({ personalQuotaMiB: -1 }), 0)
assert.equal(quotaMiB({ personalQuotaMiB: 1024 }), 1024)
const sizes = [
  { key: 'a', size: block.length },
  { key: 'b', size: block.length },
]
const queue = uploadPlan(folders, sizes, [])
assert.equal(queue.bytes, block.length)
assert.deepEqual(
  queue.pending.map((t) => t.key),
  ['a'],
)
assert.deepEqual(queue.excluded, { already: 1, owner: 1 })
assert.equal(uploadPlan(folders, sizes, [remote]).pending.length, 0)
assert.equal(uploadPlan([{ file: 'a' }], sizes, [], true).excluded.reindex, 1)
const legacy = { file: 'b', title: 'Pre-indexing entry' }
const approved = { ...uploadPlan([local, legacy], sizes, []), issues: ['a', 'b'], started: true }
assert.equal(reviewUploads([legacy, { ...local }, { file: 'c' }])(approved), approved)
const reduced = reviewUploads([legacy, { file: 'c' }])(approved)
assert.deepEqual(reduced.pending.map((row) => row.key), ['b'])
assert.deepEqual(reduced.issues, ['b'])
assert.equal(reduced.bytes, block.length)
assert.equal(reduced.excluded.changedFile, 1)
assert.equal(reviewUploads([legacy, local])(reduced), reduced)
assert.deepEqual(reviewUploads([{ ...legacy, title: 'Different' }])(reduced).pending, [])
assert.deepEqual(reviewUploads([{ ...local, digest: fakeId }])(approved).pending, [])
assert.deepEqual(reviewUploads([])(approved, new Set(['a'])).pending, [approved.pending[0]])
assert.equal(approved.pending.length, 2)
console.log('PASS offline selection, moved/missing/remote status, duplicate owners and explicit subscription')
const base = resolve(import.meta.dirname, '../.cache/queue-test')
await mkdir(base, { recursive: true })
const parent = await realpath(base)
const root = await mkdtemp(join(parent, 'offline-fixture-'))
const profile = join(root, 'cloud-v1', uid)
const files = {
  a: join(root, 'sample.wav'),
  broken: join(root, 'no-file.wav'),
  unsupported: join(root, 'note.txt'),
}
const identity = { uid }
try {
  await mkdir(profile, { recursive: true })
  await mkdir(join(root, 'cloud-v1', '202'))
  await writeFile(join(root, 'cloud-v1', '202', fakeId + '.wav'), block)
  await writeFile(files.a, block)
  await writeFile(join(root, 'art-' + hash + '.jpeg'), block)
  await writeFile(join(root, 'versions.json'), 'test')
  await writeFile(join(root, 'versions.json.new'), 'temp')
  await writeFile(join(root, 'unrelated.tmp'), 'protected')
  const yesterday = new Date(Date.now() - 86400 * 2000)
  await utimes(join(root, 'versions.json.new'), yesterday, yesterday)
  await writeFile(join(profile, hash + '.part'), block.subarray(0, 10))
  const actions = cacheActions(root, files, () => identity)
  const protectedCache = await actions.cacheReport(true)
  assert.equal(protectedCache.reclaim, 0)
  assert.equal(protectedCache.covers, block.length)
  assert.equal(protectedCache.copies, 0)
  assert.equal(protectedCache.temp, 14)
  assert.deepEqual(await actions.offlineAvailability('a', ['a', 'broken', 'unknown']), ['broken', 'unknown'])
  const cancel = actions.offlineAvailability('b', Array(4096).fill('a'))
  actions.cancelAvailability('b')
  await assert.rejects(cancel, (e) => e.name === 'AbortError')
  const initial = await actions.cacheReport(false)
  assert.equal(initial.reclaim, 8)
  await writeFile(join(root, 'versions.json'), 'replacement')
  const changed = await actions.clearCache(initial.token, false)
  assert.equal(changed.freed, 4)
  assert.equal(changed.kept, 1)
  await assert.rejects(actions.clearCache(initial.token, false))
  identity.uid = '202'
  await assert.rejects(actions.clearCache(changed.token, false))
  identity.uid = uid
  const allowed = await actions.cacheReport(false)
  assert.equal((await actions.clearCache(allowed.token, false)).freed, 11)
  assert.equal(await readFile(join(root, 'unrelated.tmp'), 'utf8'), 'protected')
  assert.deepEqual(await readFile(join(root, 'art-' + hash + '.jpeg')), block)
  assert.deepEqual(await readFile(files.a), block)
  console.log(
    'PASS cache estimates, single-use approvals, changed files, profile isolation, partial protection and cancellation',
  )
  const ctx = { uid, keys: ['a', 'broken', 'unsupported'], source: { key: 'a', path: files.a } }
  const catalog = { id: '42', albumId: '32', title: 'Catalog' }
  const changes = []
  const client = {
    accountUid: uid,
    usersPlaylistsCreate: async (title, visibility) => {
      assert.equal(visibility, 'private')
      return { kind: 3 }
    },
    usersPlaylists: async () => ({ revision: 2, tracks: [] }),
    request: {
      post: async (url, data) => {
        if (url.includes('/loader/')) throw Error('unapproved upload')
        changes.push(...JSON.parse(data.diff))
        return { revision: data.revision + 1 }
      },
    },
  }
  const items = [
    catalog,
    local,
    { ...local, file: 'x' },
    { ...catalog, audio: true },
    { ...catalog, external: true },
    { file: 'broken' },
    { file: 'unsupported' },
    { unavailable: true },
    { id: 'none' },
    offlineFile,
  ]
  const preview = await catalogPreview(client, items, files, ctx)
  assert.deepEqual(preview.ready, [0])
  assert.deepEqual(preview.local, [1])
  assert.deepEqual(preview.excluded, {
    owner: 1,
    external: 3,
    missing: 1,
    format: 1,
    unavailable: 1,
    invalid: 1,
  })
  assert.equal(preview.bytes, block.length)
  assert(!JSON.stringify(preview).includes('sample.wav'))
  const send = (rows) =>
    exportPlaylist(
      client,
      'Title',
      rows,
      files,
      () => {},
      ctx,
      () => true,
    )
  await assert.rejects(catalogPreview(client, items, files, { ...ctx, uid: '202' }))
  await assert.rejects(send(items))
  await assert.rejects(send([local]))
  await assert.rejects(send([{ ...local, stamp: 'forged' }]))
  assert.deepEqual(await send([catalog, catalog]), { added: 2, skipped: 0 })
  assert.equal(changes[0].tracks.length, 2)
  assert(!JSON.stringify(changes).includes('sample.wav'))
  console.log(
    'PASS private catalog report and export, rejected profile changes, external sources and stale local consent',
  )
  // Only in-process byte buffers and an injected fake transport, no listener, account, media player or external service.
  const calls = []
  const requests = []
  let onBegin
  const api = 'https://invalid.test/not-a-service'
  await writeFile(join(profile, 'session.bin'), JSON.stringify({ uid, base: api, deviceId: 'a'.repeat(32) }))
  const cloud = createPersonalCloud({
    data: root,
    account: () => identity,
    files,
    safeStorage: { decryptString: (value) => value.toString() },
    base: api,
    fetchImpl: async (url, request) => {
      const route = url.slice(api.length)
      if (route === '/uploads' && onBegin) {
        onBegin(request.signal)
        onBegin = null
        return new Promise((_, reject) => {
          request.signal.addEventListener('abort', () => reject(request.signal.reason), { once: true })
        })
      }
      calls.push(route)
      requests.push(request)
      if (route === '/files/' + hash)
        return new Response(block.subarray(10), {
          status: 206,
          headers: {
            'content-length': '54',
            'content-range': 'bytes 10-63/64',
          },
        })
      if (route === '/uploads') return Response.json({ offset: 5 })
      if (route === '/uploads/' + hash) return Response.json({ offset: block.length, complete: true })
      throw Error('unexpected operation')
    },
  })
  const owned = await cloud.request(ctx, {
    op: 'owned',
    sizes: true,
    keys: ['a', 'broken', 'unsupported', 'foreign'],
  })
  assert.deepEqual(
    owned.map((x) => x.key),
    ctx.keys,
  )
  assert.equal(owned[1].issue, 'missing')
  assert.equal(owned[2].issue, 'format')
  assert.equal(owned[0].size, block.length)
  assert(!JSON.stringify(owned).includes('sample.wav'))
  assert.deepEqual(await cloud.request(ctx, { op: 'owned' }), ctx.keys)
  await assert.rejects(cloud.request(ctx, { op: 'upload', key: 'a', expectedSize: 2 }))
  await assert.rejects(cloud.request(ctx, { op: 'upload', key: 'foreign' }))
  assert.equal(calls.length, 0)
  const upload = { ...queue.pending[0], op: 'upload' }
  const changedSource = { ...ctx, source: { ...ctx.source, digest: fakeId } }
  await assert.rejects(cloud.request(changedSource, upload))
  await assert.rejects(cloud.request(changedSource, { ...upload, digest: undefined }))
  assert.equal(calls.length, 0)
  const started = new Promise((resolve) => { onBegin = resolve })
  const cancelled = assert.rejects(cloud.request(ctx, upload), (e) => e.name === 'AbortError')
  const signal = await started
  await cloud.request(ctx, { op: 'cancel', uploadKey: 'b' })
  assert.equal(signal.aborted, false)
  await cloud.request(ctx, { op: 'cancel', uploadKey: 'a' })
  assert.equal(signal.aborted, true)
  await cancelled
  console.log('PASS per-row preview revisions, stale digest rejection and targeted cancellation')
  assert.equal((await cloud.request(ctx, upload)).id, hash)
  assert.equal(requests[1].headers['Upload-Offset'], '5')
  assert.deepEqual(requests[1].body, block.subarray(5))
  assert.deepEqual(
    await cloud.request(ctx, { ...remote, size: 2 * 1024 ** 2, op: 'download', quotaMiB: 1, batch: 'fixture' }),
    { quota: true },
  )
  assert.equal(calls.length, 2)
  assert.deepEqual(await cloud.request(ctx, { ...remote, op: 'download', quotaMiB: 1, batch: 'fixture' }), {
    id: hash,
  })
  assert.equal(requests.at(-1).headers.Range, 'bytes=10-')
  assert.equal((await cloudUsage(root, uid)).copies, block.length)
  assert.deepEqual(await readFile(join(profile, hash + '.wav')), block)
  await cloud.request(ctx, { ...remote, op: 'download', quotaMiB: 1, batch: 'fixture' })
  assert.equal(calls.length, 3)
  assert.deepEqual(
    await cloud.request(ctx, {
      ...remote,
      id: fakeId,
      size: 1024 ** 2,
      op: 'download',
      quotaMiB: 1,
      batch: 'fixture',
    }),
    { quota: true },
  )
  await assert.rejects(cloud.request({ ...ctx, uid: '202' }, { op: 'owned' }))
  assert.equal(calls.length, 3)
  console.log(
    'PASS verified ownership, upload and download resumption, no extra transfer of complete files, quota before I/O',
  )
} finally {
  const verified = await realpath(root)
  assert.equal(dirname(verified), parent)
  assert.match(basename(verified), /^offline-fixture-[a-zA-Z0-9]{6}$/)
  await rm(verified, { recursive: true })
}
