import assert from 'node:assert/strict'
import { createListSession } from '../src/listSession.mjs'
import { createWriter } from '../src/storage.mjs'
import { playlistProgress, playlistSource } from '../src/playlistProgress.mjs'
import { documentSource } from '../src/playlistWorker.mjs'
import { planPlaylists } from '../desktop/playlist-sync.mjs'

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

const c = { id: '33', title: 'Third' }
const exported = [
  { title: 'First', artist: 'Field' },
  { title: 'Second', artist: 'Field' },
  { title: 'Third', artist: 'Field' },
  { title: 'First', artist: 'Field' },
  { title: 'Excluded' },
  { title: 'Second', artist: 'Field' },
]
const source = await playlistSource(exported)
const marked = (slots, target) => ({ transfer: { source, slots, target } })
assert.equal(await playlistSource(exported.map(row => ({ ...row, path: 'private', notes: 'ignored' }))), source)
for (const other of [exported.toReversed(), exported.slice(1), [...exported, exported[0]]])
  assert.notEqual(await playlistSource(other), source)
assert.notEqual(await playlistSource(exported, 1), source)
for (const key of ['explicit', 'live', 'editionConflict']) {
  const variant = value => playlistSource([{ title: 'First', [key]: value }])
  assert.equal(new Set(await Promise.all([variant(true), variant(false), variant(undefined)])).size, 3)
}
assert.notEqual(await playlistSource([{ reference: 'one' }]), await playlistSource([{ reference: 'two' }]))

const first = await reopen([before]).importPlaylist(candidate('road', [a, c, a], 'Custom'), marked('+?++-?'))
assert.deepEqual(first.tracks, [a, c, a])
assert.deepEqual(Object.keys(first.importProgress).sort(), ['order', 'slots', 'source'])
assert.doesNotMatch(JSON.stringify(first.importProgress), /First|Second|Third|Field|Custom|local-a/)
assert.equal(await playlistProgress([before], source, 6), null)
const profile = JSON.parse(JSON.stringify(saved.at(-1)))
const independent = reopen([candidate('unrelated', [a, c, a])])
const ownCopy = await independent.importPlaylist(candidate('my-copy', [a, c, a]), { ...marked('+?++-?'), copy: true })
assert.equal(ownCopy.importProgress.source, source)
assert.equal(saved.at(-1)[1].importProgress, undefined)
const detached = new AbortController()
const initialCount = saved.length
const pending = reopen([]).importPlaylist(candidate('cancel', [a, c, a]), {
  ...marked('+?++-?'), signal: detached.signal,
})
detached.abort()
await assert.rejects(pending, { name: 'AbortError' })
assert.equal(saved.length, initialCount)
const target = { ...profile[0], title: 'Renamed', pinned: true, shared: true, folder: 'Home', cover: 'art' }
let active = [before, target, fromCloud]
const edit = createListSession(active, rows => { active = rows }, writer, async ({ lists }) => saved.push(lists))
assert.deepEqual(await playlistProgress(active, source, 6), { list: target, slots: '+?++-?' })
const completed = candidate('ignore-new-id', [{ ...a, title: 'New tag' }, b, c, a, b])
const beforeRetry = saved.length
assert.deepEqual(await edit.importPlaylist(completed, marked('++++-+')), { changed: true })
assert.deepEqual(await edit.importPlaylist(completed, marked('++++-+', first)), { changed: true })
assert.deepEqual(await edit.importPlaylist(completed, marked('++++?-', target)), { changed: true })
assert.deepEqual(await edit.importPlaylist(candidate('replaced', [b, a, c, a]), marked('++++-?', target)), { changed: true })
assert.deepEqual(await edit.importPlaylist(candidate('dropped', [a, b, a]), marked('++?+-?', target)), { changed: true })
assert.equal(saved.length, beforeRetry)
const partial = await edit.importPlaylist(candidate('middle', [a, b, c, a]), marked('++++-?', target))
assert.equal(partial.importProgress.slots, '++++-?')
const done = await edit.importPlaylist(completed, marked('++++-+', partial))
assert.deepEqual(done, { ...target, importProgress: done.importProgress, tracks: [a, b, c, a, b] })
assert.deepEqual(active, [before, done, fromCloud])
assert.deepEqual(saved.at(-1), active)
assert.equal(saved.length, beforeRetry + 2)
assert.deepEqual(await edit.importPlaylist(completed, marked('++++-+', partial)), { changed: true })
assert.equal(saved.length, beforeRetry + 2)
const copyProgress = await edit.importPlaylist(completed, { ...marked('++++-+', done), copy: true })
assert.equal(copyProgress.importProgress, undefined)
assert.deepEqual(await playlistProgress(active, source, 6), { list: done, slots: '++++-+' })
assert.deepEqual(active, [completed, before, done, fromCloud])
assert.equal(documentSource(done).importProgress, undefined)
const cloud = planPlaylists({
  state: { revision: 1, data: { playlists: [], queue: [] } },
  playlists: [{ ...done, shared: false, tracks: [b, c] }],
  available: new Set(), owned: new Map(), seen: new Set(),
})
assert.equal(cloud.sent, 1)
assert.doesNotMatch(JSON.stringify(cloud.data), /importProgress|slots|source|order/)
console.log('PASS resumed transfers across reload, profiles, renames, multiple gaps, repeats, overrides, exclusions and private metadata')

const legacy = reopen([candidate('old', [a, c])])
const n = saved.length
const proposal = await legacy.importPlaylist(candidate('new', [a, b, c]), marked('+++'))
assert.equal(proposal.legacy.list.id, 'old')
assert.equal(proposal.legacy.slots, '+?+')
for (const [lists, tracks] of [
  [[candidate('one', [a, c]), candidate('two', [a, c])], [a, b, c]],
  [[candidate('ambiguous', [a, c])], [a, a, b, c]],
  [[candidate('prefix', [a, b])], [a, b, c]],
  [[candidate('suffix', [b, c])], [a, b, c]],
]) {
  const options = marked('+'.repeat(tracks.length))
  assert.deepEqual(await reopen(lists).importPlaylist(candidate('new', tracks), options), { possible: true })
}
assert.equal(saved.length, n)
const accepted = await legacy.importPlaylist(candidate('ignored', [a, b, c]), {
  transfer: { source, slots: '+++', target: proposal.legacy.list, legacy: true },
})
assert.equal(accepted.id, 'old')
assert.deepEqual(accepted.tracks, [a, b, c])
assert.deepEqual(saved.at(-1), [accepted])
for (const changed of [
  { ...target, tracks: [a, a, c] },
  { ...target, tracks: [a, c] },
  { ...target, tracks: [b, c, a] },
  { ...target, importProgress: { ...target.importProgress, slots: '++?+-?' } },
  { ...target, importProgress: { ...target.importProgress, order: 'invalid' } },
]) {
  assert.equal((await playlistProgress([changed], source, 6)).conflict, true)
}
assert.equal((await playlistProgress([target, first], source, 6)).conflict, true)
console.log('PASS unambiguous legacy subsequence requires confirmation, edited or ambiguous playlists are protected')

for (const race of ['fail', 'edit', 'remove', 'other']) {
  let state = [target]
  const gate = Promise.withResolvers()
  const started = Promise.withResolvers()
  const writes = []
  const persist = ({ lists }) => writes.push(lists)
  const changes = createWriter(persist, error => { throw error })
  const session = createListSession(state, rows => { state = rows }, changes, async patch => {
    started.resolve()
    await gate.promise
    if (race === 'fail') throw Error('disk full')
    persist(patch)
  })
  const saving = session.importPlaylist(completed, marked('++++-+', target))
  const again = session.importPlaylist(completed, marked('++++-+', target))
  await started.promise
  assert.deepEqual(state, [target])
  if (race === 'edit') session.set([candidate(target.id, [a, a, c])])
  if (race === 'remove') session.set([])
  if (race === 'other') session.set([fromCloud, target])
  gate.resolve()
  if (race === 'fail') {
    await Promise.all([assert.rejects(saving, /disk full/), assert.rejects(again, /disk full/)])
    assert.deepEqual(writes, [])
    assert.deepEqual(state, [target])
    continue
  }
  const result = await saving
  await again
  await changes.flush()
  assert.deepEqual(writes.at(-1), state)
  if (race === 'other') assert.deepEqual(state, [fromCloud, done])
  else assert.deepEqual(result, { changed: true })
  if (race === 'remove') assert.deepEqual(state, [])
  if (race === 'edit') {
    assert.deepEqual(state[0].tracks, [a, a, c])
    assert.equal((await playlistProgress(state, source, 6)).conflict, true)
  }
}
console.log('PASS concurrent changes and failed commits preserve the latest data without a detached import')
