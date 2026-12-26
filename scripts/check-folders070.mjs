import assert from 'node:assert/strict'
import { createHash, randomUUID } from 'node:crypto'
import { copyFile, mkdir, mkdtemp, realpath, rename, rm, stat, utimes, writeFile } from 'node:fs/promises'
import { basename, dirname, join, resolve } from 'node:path'
import { cancelFolder, compareFolder, folderTask, inspectAudio } from '../desktop/folders.mjs'
import { silentWave } from './fixture.mjs'

const area = resolve('.cache/v05')
await mkdir(area, { recursive: true })
const parent = await realpath(area)
const sandbox = await mkdtemp(join(parent, 'qa-folders-'))
const root = join(sandbox, 'Музыка')
const album = join(root, 'Альбом')
const art = join(sandbox, 'covers')
const id = randomUUID()
const task = (action, work = {}) => folderTask(action, { id, root, ...work }, art)
const signal = new AbortController().signal
const compare = (mode, known, candidates) => compareFolder(mode, known, candidates, signal)
const digest = (data) => createHash('sha256').update(data).digest('hex')

try {
  await mkdir(album, { recursive: true })
  await mkdir(art)
  const first = join(album, 'Первая.WAV')
  const second = join(album, 'Вторая.wav')
  const outside = join(sandbox, 'outside.wav')
  const one = silentWave(1)
  await writeFile(first, one)
  await writeFile(second, silentWave(2))
  await writeFile(outside, one)
  await writeFile(join(album, 'ignored.txt'), 'ignore')
  const original = await inspectAudio(first, root, art, 'stable', signal)
  assert.equal(original.track.file, 'stable')
  assert.equal(original.track.id, 'local-stable')
  assert.equal(original.track.title, 'Первая')
  assert.equal(original.track.seconds, 1)
  assert.equal(original.track.digest, digest(one))
  assert.equal(original.digest, digest(one))
  assert.equal(original.bytes, one.length)
  assert.equal(original.modified, (await stat(first, { bigint: true })).mtimeNs.toString())
  await assert.rejects(inspectAudio(outside, root, art, 'reject', signal))
  await assert.rejects(inspectAudio(join(album, 'ignored.txt'), root, art, 'reject', signal))

  const listed = await task('list', { known: [] })
  assert.deepEqual(listed.paths, [first, second].sort())
  const scanned = await task('scan', { mode: 'add', paths: listed.paths })
  assert(scanned.every((row) => row?.track.file && row.track.digest === row.digest))
  const added = await task('compare', { mode: 'add', known: [], candidates: scanned })
  assert.equal(added.proposed.length, 2)
  assert(await task('check', added))
  const known = scanned.map((row) => ({ path: row.path, digest: row.digest, key: row.track.file }))
  const repeat = await task('list', { known })
  assert.deepEqual(repeat.paths, [])
  assert.equal(repeat.duplicates, 2)
  assert.deepEqual((await compare('add', known, scanned)).proposed, [])
  assert.deepEqual((await task('list', { root: album, known })).paths, [])
  const duplicate = await task('scan', { mode: 'add', paths: [outside, join(root, 'lost.wav')] })
  assert.deepEqual(duplicate, [null, null])
  console.log('PASS folder scan, metadata, hash, path guard, repeated and overlapping imports')

  const renamed = join(root, 'Переименованная.wav')
  await rename(first, renamed)
  const timestamp = 1700000000
  await utimes(renamed, timestamp, timestamp)
  const [candidate] = await task('scan', { mode: 'repair', paths: [renamed] })
  assert.equal(candidate.digest, original.digest)
  const moved = await compare('repair', known, [candidate])
  assert.equal(moved.missing, 1)
  assert.equal(moved.proposed.length, 1)
  const matched = moved.proposed[0]
  assert.equal(matched.verified, true)
  assert.equal(matched.old, first)
  assert.equal(matched.path, renamed)
  assert.equal(matched.key, known.find((entry) => entry.path === first).key)
  assert(await task('check', moved))
  assert.deepEqual((await compare('add', known, [candidate])).proposed, [])
  const repaired = known.map((row) => (row.path === first ? { ...row, path: renamed } : row))
  assert.deepEqual((await compare('repair', repaired, [candidate])).proposed, [])
  assert.deepEqual((await task('list', { known: repaired })).paths, [])

  const other = join(album, 'Копия.wav')
  await copyFile(renamed, other)
  const pair = await task('scan', { mode: 'repair', paths: [renamed, other] })
  for (const choices of [pair, pair.slice().reverse()]) {
    const ambiguous = await compare('repair', known, choices)
    assert.equal(ambiguous.ambiguous, 1)
    assert.deepEqual(ambiguous.proposed, [])
  }
  const twin = { key: 'other', path: join(sandbox, 'old-copy.wav'), digest: original.digest }
  assert.deepEqual((await compare('repair', [...known, twin], [candidate])).proposed, [])
  const legacy = { key: 'legacy', path: join(sandbox, basename(renamed)) }
  const manual = await compare('repair', [legacy], [candidate])
  assert.equal(manual.proposed.length, 1)
  assert.equal(manual.proposed[0].verified, false)
  assert.deepEqual(
    (await compare('repair', [{ ...legacy, digest: digest(silentWave(3)) }], [candidate])).proposed,
    [],
  )
  const sameName = join(album, basename(renamed))
  await copyFile(renamed, sameName)
  const named = await task('scan', { mode: 'repair', paths: [renamed, sameName] })
  assert.deepEqual((await compare('repair', [legacy], named)).proposed, [])
  console.log('PASS rename keeps ID, ambiguous hashes and names require resolution, legacy confirmation')

  await writeFile(first, one)
  await assert.rejects(task('check', moved))
  await rename(first, join(album, 'back.wav'))
  // A stale repair must not bind different content with the same timestamp and length.
  const modified = Buffer.from(one)
  modified[modified.length - 1] = 1
  await writeFile(renamed, modified)
  await utimes(renamed, timestamp, timestamp)
  const stamp = await stat(renamed)
  assert.equal(stamp.size, matched.bytes)
  assert.equal((await stat(renamed, { bigint: true })).mtimeNs.toString(), matched.modified)
  await assert.rejects(task('check', moved))
  await writeFile(renamed, silentWave(3))
  await assert.rejects(task('check', moved))
  const running = task('scan', { mode: 'add', paths: [renamed, second] })
  const concurrent = task('list', { known: [] })
  cancelFolder(id)
  await Promise.all([assert.rejects(running), assert.rejects(concurrent)])
  assert((await task('list', { known: [] })).paths.includes(renamed))
  console.log('PASS stale approvals rejected, exclusive job, cancellation and retry')
} finally {
  if (
    (await realpath(sandbox)) !== sandbox ||
    dirname(sandbox) !== parent ||
    !basename(sandbox).startsWith('qa-folders-')
  ) {
    throw Error('Unexpected temporary folder location')
  }
  await rm(sandbox, { recursive: true, force: false })
}
