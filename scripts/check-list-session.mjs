import assert from 'node:assert/strict'
import { createListSession } from '../src/listSession.mjs'
import { createWriter } from '../src/storage.mjs'

const before = { id: 'existing', shared: true, tracks: [] }
const created = { id: 'new', shared: false, tracks: [{ id: 'a', version: 'Live' }, { id: 'a', version: 'Live' }] }
const fromCloud = { id: 'other', tracks: [] }
for (const concurrent of [true, false]) {
  for (const fail of [true, false]) {
    const saved = [], published = []
    const gate = Promise.withResolvers()
    const started = Promise.withResolvers()
    const writer = createWriter(async (patch) => saved.push(patch.lists), (error) => { throw error })
    const session = createListSession([before], rows => published.push(rows), writer, async (patch) => {
      started.resolve()
      await gate.promise
      if (fail) throw new Error('disk full')
      saved.push(patch.lists)
    })
    const transfer = session.insert(created)
    await started.promise
    await assert.rejects(session.insert(created))
    assert.equal(published.length, 0)
    if (concurrent) session.set(current => [fromCloud, ...current])
    gate.resolve()
    if (fail) await assert.rejects(transfer, /disk full/)
    else assert.equal(await transfer, created)
    await writer.flush()
    const expected = [...(fail ? [] : [created]), ...(concurrent ? [fromCloud] : []), before]
    assert.deepEqual(published.at(-1) || [before], expected)
    assert.deepEqual(saved.at(-1) || [before], expected)
    assert.equal(saved.length, Number(!fail) + Number(concurrent))
  }
}
console.log('PASS playlists persist before success, duplicate press, disk failure and concurrent cloud edits')

const a = { id: 'local-a', file: 'a', title: 'First' }
const b = { id: '22', title: 'Second' }
const candidate = (id, tracks = [a, b, a], title = 'Road') => ({ id, tracks, title, shared: false })
const original = { ...candidate('first'), pinned: true, shared: true, folder: 'Home' }
const saved = []
const writer = createWriter(async (patch) => saved.push(patch.lists), (error) => { throw error })
const reopen = (lists) => createListSession(structuredClone(lists), () => {}, writer, async (patch) => saved.push(patch.lists))
let session = reopen([original])
const duplicate = { duplicate: true }
assert.deepEqual(await session.importPlaylist(candidate('ignored', [a, { ...b, id: 22, title: 'Updated' }, a])), duplicate)
assert.equal(saved.length, 0)
for (const list of [
  candidate('name', [a, b, a], 'Other'),
  candidate('order', [a, a, b]),
  candidate('repeat', [a, b]),
  candidate('recording', [a, { ...b, id: '23' }, a]),
]) assert.equal(await session.importPlaylist(list), list)
assert.equal(saved.length, 4)
session = reopen(saved.at(-1))
assert.deepEqual(await session.importPlaylist(candidate('after-restart')), duplicate)
assert.equal(saved.length, 4)
const copy = candidate('copy')
assert.equal(await session.importPlaylist(copy, { copy: true }), copy)
assert.deepEqual(saved.at(-1)[0].tracks.map(t => t.id), ['local-a', '22', 'local-a'])
assert.deepEqual(saved.at(-1).at(-1), original)
assert.deepEqual(await session.importPlaylist(candidate('again')), duplicate)
assert.equal(saved.length, 5)
console.log('PASS repeated imports after restart, explicit copy, different name, order, repeated and replaced tracks')

for (const external of ['none', 'before', 'during', 'fail']) {
  const gate = Promise.withResolvers()
  const started = Promise.withResolvers()
  const stored = []
  const write = async (patch) => stored.push(patch.lists)
  const writer = createWriter(write, (error) => { throw error })
  const session = createListSession([], () => {}, writer, async (patch) => {
    started.resolve()
    await gate.promise
    if (external === 'fail') throw Error('disk full')
    await write(patch)
  })
  const imported = candidate('import')
  const first = session.importPlaylist(imported)
  const again = session.importPlaylist(candidate('racing'))
  if (external === 'before') session.set([original])
  else await started.promise
  if (external === 'during') session.set([original])
  gate.resolve()
  if (external === 'fail') {
    await Promise.all([assert.rejects(first, /disk full/), assert.rejects(again, /disk full/)])
    assert.equal(stored.length, 0)
    continue
  }
  assert.deepEqual(await first, external === 'none' ? imported : duplicate)
  assert.deepEqual(await again, duplicate)
  await writer.flush()
  assert.deepEqual(stored.at(-1), [external === 'none' ? imported : original])
  assert.equal(stored.length, external === 'during' ? 2 : 1)
  assert.ok(stored.every(rows => rows.length === 1), 'no committed snapshot contains an unintended duplicate')
}
console.log('PASS racing imports, matching sync before or during write, failure propagation')
