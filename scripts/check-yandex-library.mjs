import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { link, mkdir, mkdtemp, readFile, realpath, rm, symlink, writeFile } from 'node:fs/promises'
import { dirname, join, resolve } from 'node:path'
import { cacheActions, savedCopies, savedCopy } from '../desktop/cacheCare.mjs'
import { createYandexFiles } from '../desktop/yandex-files.mjs'
import { yandexLibrary } from '../desktop/yandex-library.mjs'
import { sharedTracks } from '../src/playlistView.mjs'
import { cloudTracks, planPlaylists } from './playlist-sync.mjs'

const root = resolve(import.meta.dirname, '../.cache/queue-test')
await mkdir(root, { recursive: true })
const parent = await realpath(root)
const dir = await mkdtemp(join(parent, 'yandex-'))
const originalFetch = globalThis.fetch
const uid = '321'
let creates = 0,
  posts = 0,
  uploads = 0,
  external = 0
const files = { mine: join(dir, 'private-name.wav') }
const destination = { kind: 1200, uid: 321, visibility: 'private', trackCount: 0 }
let host = 'loader.music.yandex.net'
let fail = false,
  changeProfile = false
const client = {
  accountUid: Number(uid),
  baseUrl: 'https://api.music.yandex.net',
  withOptions({ signal }) {
    signal.throwIfAborted()
    return this
  },
  async usersPlaylistsCreate(title, visibility) {
    assert.equal(title, 'Luma · Мои файлы')
    assert.equal(visibility, 'private')
    creates++
    return destination
  },
  async usersPlaylistsList() {
    return [{ ...destination, kind: 1111, visibility: 'public' }, destination]
  },
  request: {
    async post(value) {
      const url = new URL(value)
      if (url.pathname.endsWith('/change')) return {}
      assert.equal(url.pathname, '/loader/upload-url')
      assert.equal(url.searchParams.get('playlist-id'), '321:1200')
      assert.equal(url.searchParams.get('path'), 'A - B.wav')
      if (changeProfile) active = null
      return { 'ugc-track-id': String(++posts), 'post-target': 'https://' + host + '/post' }
    },
  },
}
let active = client
const create = () =>
  createYandexFiles({
    files,
    account: () => ({ uid }),
    library: yandexLibrary(dir, () => active, files),
  })
let cloud = create()
const inventory = (automatic = false) =>
  cloud.request({ uid }, { op: 'files', destination: 'yandex', automatic })
const contents = async (text) => {
  const data = Buffer.from(text)
  await writeFile(files.mine, data)
  const digest = createHash('sha256').update(data).digest('hex')
  const source = { key: 'mine', path: files.mine, digest }
  const request = {
    key: 'mine',
    op: 'upload',
    title: 'B',
    artist: 'A',
    digest,
    expectedSize: data.length,
    destination: 'yandex',
    automatic: true,
  }
  return (options = {}) => cloud.request({ uid, source }, { ...request, ...options })
}
async function checkSavedCopies() {
  const root = join(dir, 'cloud-v1')
  const own = join(root, uid)
  const another = join(root, '654')
  const id = 'a'.repeat(64)
  const other = 'b'.repeat(64)
  const partial = 'c'.repeat(64)
  const file = join(own, id + '.flac')
  const index = join(own, 'index.json')
  assert.deepEqual(await savedCopies(dir, uid), [])
  await mkdir(own, { recursive: true })
  await mkdir(another)
  await writeFile(file, 'fixture')
  await writeFile(join(own, partial + '.part'), 'unfinished')
  await writeFile(join(another, other + '.mp3'), 'other')
  await mkdir(join(own, 'd'.repeat(64) + '.wav'))
  await symlink(another, join(root, '999'), process.platform === 'win32' ? 'junction' : 'dir')
  for (const invalid of [undefined, '', '../654', '999', '555', [uid]]) {
    assert.deepEqual(await savedCopies(dir, invalid), [])
    assert.equal(await savedCopy(dir, invalid, other), null)
  }
  assert.deepEqual(await savedCopies(dir, uid), [{ id }])
  assert.deepEqual(await savedCopies(dir, '654'), [{ id: other }])
  const metadata = { id, title: 'Saved', artist: 'Example', seconds: 3.5 }
  await writeFile(index, JSON.stringify([{ ...metadata, id: other }, { ...metadata, file: 'ignore', url: 'ignore' }]))
  const copies = await savedCopies(dir, Number(uid))
  assert.deepEqual(copies, [metadata])
  const linked = join(another, 'duplicate.json')
  await link(index, linked)
  assert.deepEqual(await savedCopies(dir, uid), [{ id }], 'Ignore linked metadata')
  await rm(linked)
  const invalidRows = [
    null,
    { id, title: 1 },
    { id, title: 'x'.repeat(513) },
    { ...metadata, artist: 'a\nb' },
    { ...metadata, seconds: '3' },
    { ...metadata, seconds: -1 },
  ]
  for (const invalid of ['[', '{}', JSON.stringify(invalidRows)]) {
    await writeFile(index, invalid)
    assert.deepEqual(await savedCopies(dir, uid), [{ id }])
  }
  assert.deepEqual(await savedCopy(dir, uid, id), { path: file, size: 7 })
  for (const unavailable of [other, partial, 'd'.repeat(64), '', '../654/' + other, [id]]) {
    assert.equal(await savedCopy(dir, uid, unavailable), null)
  }
  const rows = [id, other, partial, id].map((digest) => ({ file: 'cloud-' + digest }))
  const resolved = sharedTracks(rows, [], copies.map((t) => t.id))
  assert.deepEqual(resolved.available, [rows[0], rows[3]])
  assert.deepEqual([...resolved.missing], [rows[1], rows[2]])
  const actions = cacheActions(dir, {}, () => ({ uid }))
  const report = await actions.cacheReport(false)
  assert.equal(report.copyCount, 1)
  assert.equal(report.partialCount, 1)
  await actions.clearCache(report.token, false)
  assert.equal(await readFile(file, 'utf8'), 'fixture')
  assert.equal(await readFile(join(own, partial + '.part'), 'utf8'), 'unfinished')
  await rm(file)
  assert.equal(await savedCopy(dir, uid, id), null, 'Never reuse a stale path after file removal')
  console.log('PASS profile-scoped saved copies, legacy playlist order, ignored links and preserved partial files')
}
try {
  globalThis.fetch = async (url, opts) => {
    if (url.hostname !== 'loader.music.yandex.net') external++
    assert.equal(url.hostname, 'loader.music.yandex.net')
    assert.equal(opts.redirect, 'error')
    assert.equal(opts.body.get('file').name, 'A - B.wav')
    assert.deepEqual(Buffer.from(await opts.body.get('file').arrayBuffer()), await readFile(files.mine))
    uploads++
    if (fail) throw Error('connection lost')
    return new Response(null, { status: 201 })
  }
  await checkSavedCopies()
  const first = await contents('synthetic file one')
  const keys = await cloud.request({ uid, keys: ['mine'] }, {
    op: 'owned', sizes: true, keys: ['other', 'mine', 'mine', 'cloud-' + 'e'.repeat(64)],
  })
  assert.deepEqual(keys.map((row) => row.key), ['mine'])
  await assert.rejects(cloud.request({ uid: '999' }, { op: 'files', destination: 'yandex' }))
  await assert.rejects(cloud.request({ uid }, { op: 'download' }))
  await assert.rejects(first({ automatic: true, digest: undefined }))
  await assert.rejects(first({ key: 'other' }))
  await assert.rejects(first({ digest: '0'.repeat(64) }))
  await assert.rejects(first({ destination: undefined }))
  assert.equal(creates, 0)
  const { id } = await first()
  assert.equal(uploads, 1)
  const receipts = yandexLibrary(dir, () => active, files)
  const owned = new Map([['mine', id]])
  const yandex = receipts.links(uid, new Set([id]))
  const row = { id: 'local-a', file: 'mine', digest: id, title: 'B', artist: 'A', seconds: 4 }
  assert.equal(receipts.links('99', new Set([id])).size, 0)
  assert.equal(cloudTracks([row], new Map(), new Set(), yandex), undefined)
  const queue = cloudTracks([row], owned, new Set(), yandex)
  assert.deepEqual(queue, [{ id: '1', title: 'B', artist: 'A', seconds: 4 }])
  const result = planPlaylists({
    state: { revision: 1, data: { playlists: [], queue: [] } },
    playlists: [{ id: '1', title: 'Test', tracks: [row] }],
    owned,
    available: new Set(),
    seen: new Set(),
    yandex,
  })
  assert.deepEqual(result.data.playlists[0].tracks, queue)
  cloud = create()
  assert.deepEqual(
    (await inventory()).files.map((row) => row.id),
    [id],
  )
  assert.equal((await first()).existing, true)
  const second = await contents('synthetic file two')
  // Keep the existing private playlist by kind even if its owner changed the name.
  destination.title = 'My original library'
  destination.visibility = 'public'
  await assert.rejects(second(), /приватность/)
  destination.visibility = 'private'
  host = 'untrusted.invalid'
  await assert.rejects(second())
  host = 'loader.music.yandex.net'
  changeProfile = true
  await assert.rejects(second())
  active = client
  changeProfile = false
  assert.equal(uploads, 1)
  fail = true
  await assert.rejects(second())
  fail = false
  cloud = create()
  assert.equal((await inventory()).uncertain, 1)
  assert.equal(receipts.links(uid, new Set((await inventory(true)).files.map((t) => t.id))).size, 1)
  assert.equal((await inventory(true)).files.length, 2)
  await assert.rejects(second(), /незавершённую/)
  assert.equal(uploads, 2)
  await second({ automatic: false, retryUnconfirmed: true })
  assert.equal((await inventory()).uncertain, 0)
  assert.equal((await inventory()).files.length, 2)
  assert.equal(uploads, 3)
  assert.equal(creates, 1)
  assert.equal(external, 0)
  console.log(
    'PASS private Yandex destination, owner, session, changed file, interrupted reply, durable receipts, no Luma requests',
  )
} finally {
  globalThis.fetch = originalFetch
  assert.equal(dirname(await realpath(dir)), parent)
  await rm(dir, { recursive: true, force: true, maxRetries: 4, retryDelay: 100 })
}
