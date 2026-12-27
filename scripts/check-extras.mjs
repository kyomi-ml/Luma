import assert from 'node:assert/strict'
import { EventEmitter } from 'node:events'
import {
  normalize,
  duplicates,
  fresh,
  smart,
  summary,
  selectVersion,
  describe,
  discover,
} from '../src/library.mjs'
import { presence, helpers } from '../desktop/bridge.mjs'
const now = Date.now()
const a = { id: 'a', title: 'Ёлка', artist: 'One', at: now, seconds: 150 }
const b = { ...a, id: 'b', title: ' елка!', file: 'local', seconds: 230 }
const c = { ...a, id: 'c', title: 'Jazz', artist: 'Two', explicit: true }
const list = [a, b, c]
assert.equal(normalize(a.title), normalize(b.title))
assert.deepEqual(duplicates(list), [[a, b]])
assert.deepEqual(fresh(list, [b, { ...c, failed: true }], 1, now), [c])
assert.deepEqual(fresh(list, [b], 1, now + 86400000), list)
assert.deepEqual(smart(list, { term: 'елка one', duration: 3 }), [a])
assert.deepEqual(smart(list, { mode: 'local' }), [b])
assert.deepEqual(smart(list, { mode: 'lossless' }, { a: 'FLAC · Lossless' }), [a])
assert.deepEqual(smart(list, { mode: 'clean' }), [a, b])
assert.equal(summary([...list, { ...c, failed: true }]).distinct, 2)
assert.equal(summary(list, now - 1, now).total, 0)
assert.deepEqual(summary(list).artists[0], ['One', 2])
const merge = (base, patch) => ({ ...base, ...patch })
assert.equal(selectVersion(a, 'custom', c, b, merge).file, 'local')
assert.equal(selectVersion(a, 'catalog', c, b, merge), a)
assert.equal(selectVersion(a, 'original', c, b, merge).title, 'Jazz')
// Album and artist cards can directly supply a restored row, and playlists
// may persist it. A saved catalogue override still has to clear its flags.
const catalog = { id: '52', title: 'Catalog', artist: 'Fixture' }
const restored = { ...catalog, title: 'Restored', audio: true }
const local = { ...catalog, id: 'local-unit', file: 'unit', title: 'Local' }
const custom = { file: 'replacement', title: 'Custom' }
for (const row of [catalog, restored, { ...restored, changed: true }]) {
  const ordinary = selectVersion(row, 'catalog', restored, custom, merge)
  assert(!ordinary.audio && !ordinary.changed && !ordinary.file)
  assert.equal(selectVersion(row, 'original', restored, custom, merge).audio, true)
  assert.equal(selectVersion(row, '', restored, undefined, merge).audio, true)
  for (const choice of ['', 'custom']) {
    const picked = selectVersion(row, choice, restored, custom, merge)
    assert.equal(picked.file, custom.file)
    assert(!picked.audio)
    assert.equal(picked.id, row.id)
  }
}
assert.deepEqual(selectVersion(local, '', restored, undefined, merge), local)
assert.deepEqual(selectVersion(local, 'catalog', restored, custom, merge), local)
assert.equal(selectVersion(local, 'custom', restored, custom, merge).file, custom.file)
assert.equal(selectVersion(catalog, 'custom', undefined, { ...custom, id: 'wrong' }, merge).id, catalog.id)
assert.equal(restored.audio, true)
assert(!('changed' in restored))
assert.equal(describe('джаз для работы')[0], 'jazz focus')
assert.deepEqual(
  await discover(
    async (_, q) => {
      if (q === 'focus') throw Error()
      return { tracks: list }
    },
    'джаз для работы',
    [b],
    1,
  ),
  [c],
)
await assert.rejects(
  discover(
    async () => {
      throw Error()
    },
    'jazz',
    [],
    0,
  ),
)
const id = '123456789012345678'
const events = []
let closed = false
const rpc = presence(() => {
  const pipe = new EventEmitter()
  pipe.destroy = () => {
    closed = true
    queueMicrotask(() => pipe.emit('close'))
  }
  pipe.write = (buf) => {
    const op = buf.readUInt32LE(0)
    const data = JSON.parse(buf.subarray(8))
    events.push(data)
    const answer = Buffer.from(JSON.stringify(op ? { cmd: 'SET_ACTIVITY' } : { evt: 'READY' }))
    const header = Buffer.alloc(8)
    header.writeUInt32LE(1)
    header.writeUInt32LE(answer.length, 4)
    queueMicrotask(() => {
      pipe.emit('data', header)
      pipe.emit('data', answer)
    })
  }
  queueMicrotask(() => pipe.emit('connect'))
  return pipe
})
await rpc.publish(null, b)
await assert.rejects(rpc.publish('abc', a))
assert.equal(events.length, 0)
await rpc.publish(id, b)
assert.equal(events[0].client_id, id)
assert.equal(events[1].args.activity.details, b.title)
assert.ok(!JSON.stringify(events).includes('local'))
await rpc.publish(id, null)
assert.equal(events[2].args.activity, null)
await rpc.publish(null, c)
assert.equal(closed, true)
const bridge = helpers({ root: '.' })
assert.deepEqual(Object.keys(bridge.actions).sort(), [
  'directControl', 'directStart', 'directStop', 'exclusive', 'pcm', 'presence',
])
assert.equal(bridge.actions.pcm('idle', new Float32Array(2048)), false)
bridge.cleanup()
console.log('PASS smart lists, discovery, versions, stats, Discord mock and audio bridge')
