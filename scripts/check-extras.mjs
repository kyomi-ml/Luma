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
const job = new EventEmitter()
job.postMessage = () => {}
let killed = false
job.kill = () => {
  killed = true
}
const api = helpers({ utilityProcess: { fork: () => job }, root: '.' }).actions
const task = api.infer('split', new Float32Array(687960))
assert.throws(() => api.infer('translate', 'hello'))
api.cancelAI('translate')
assert.equal(killed, false)
job.emit('message', { result: 42 })
assert.equal(await task, 42)
assert.throws(() => api.infer('translate', 'hello'))
api.cancelAI('split')
assert.equal(killed, true)
console.log('PASS smart lists, discovery, versions, stats, Discord protocol mock and audio job cancellation')
