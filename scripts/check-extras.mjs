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
const workers = []
let failSpawn = false
const utilityProcess = {
  fork() {
    if (failSpawn) throw Error('synthetic spawn failure')
    const worker = new EventEmitter()
    worker.killed = false
    worker.kill = () => {
      worker.killed = true
    }
    worker.postMessage = (_msg, done) => {
      worker.sent = done
      return false // A full Node IPC queue is not a failed send.
    }
    workers.push(worker)
    return worker
  },
}
const bridge = helpers({ utilityProcess, root: '.' })
const api = bridge.actions
const split = () => api.infer('split', new Float32Array(687960))
const translate = () => api.infer('translate', 'hello')
const current = () => workers.at(-1)
try {
  const task = split()
  const job = current()
  job.sent(null)
  assert.throws(translate, { code: 'AI_BUSY' })
  api.cancelAI('translate')
  assert.equal(job.killed, false)
  job.emit('message', { result: 42 })
  assert.equal(await task, 42)
  assert.throws(() => api.infer('translate', null))
  assert.equal(job.killed, false)
  const nextTask = translate()
  const second = current()
  assert.equal(job.killed, true)
  assert.equal(workers.length, 2)
  job.emit('message', { result: 'stale' })
  job.emit('exit')
  api.cancelAI('split')
  assert.equal(second.killed, false)
  second.emit('message', { result: 'ok' })
  assert.equal(await nextTask, 'ok')

  const returned = split()
  assert.equal(second.killed, true)
  second.emit('error', Error('late failure'))
  second.emit('message', { error: true })
  current().emit('message', { result: 43 })
  assert.equal(await returned, 43)
  api.cancelAI('split')
  assert.equal(current().killed, true)

  failSpawn = true
  await assert.rejects(translate(), { code: 'AI_EXIT' })
  failSpawn = false
  for (const event of ['error', 'exit', 'disconnect']) {
    const failed = translate()
    current().emit(event, event === 'error' ? Error('spawn') : 1)
    await assert.rejects(failed, { code: 'AI_EXIT' })
  }
  const retry = translate()
  const reused = current()
  const lateSend = reused.sent
  reused.emit('message', { result: 'recovered' })
  assert.equal(await retry, 'recovered')
  const send = translate()
  assert.equal(current(), reused)
  lateSend(Error('stale callback'))
  assert.equal(reused.killed, false)
  reused.sent(Error('send failed'))
  await assert.rejects(send, { code: 'AI_EXIT' })
  assert.equal(reused.killed, true)

  const warm = translate()
  const broken = current()
  broken.emit('message', { result: 'ready' })
  await warm
  broken.postMessage = () => {
    throw Error('channel closed')
  }
  await assert.rejects(translate(), { code: 'AI_EXIT' })
  assert.equal(broken.killed, true)
  const retrySplit = split()
  broken.emit('message', { result: 'stale' })
  broken.emit('error', Error('stale error'))
  broken.emit('exit')
  current().emit('message', { result: 44 })
  assert.equal(await retrySplit, 44)
  const stopped = split()
  api.cancelAI('split')
  await assert.rejects(stopped, { code: 'AI_CANCELLED' })
  const load = split()
  current().emit('message', { error: true })
  await assert.rejects(load, { code: 'AI_LOAD' })
} finally {
  bridge.cleanup()
}
console.log('PASS smart lists, discovery, versions, stats, Discord mock, model switching, IPC errors and retry')
