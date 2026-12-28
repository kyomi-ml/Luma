import assert from 'node:assert/strict'
import { QueueOrder } from '../src/queueOrder.mjs'
import { insertBatch, continueQueue, moveQueue } from '../src/queuePlan.mjs'
import { bounded, failureAction, playbackFailure, retryWait, shareMoment } from '../src/transportPlan.mjs'
import { selectLanguage } from '../src/uiText.mjs'
import { queueText } from '../src/queueText.mjs'

const row = (id) => Object.freeze({ id: String(id), title: 'Test ' + id, artist: 'Example' })
const a = row(10),
  b = row(11),
  c = row(12)
const original = Object.freeze([a, b, a, c])
const restore = (route) =>
  new QueueOrder(
    structuredClone(route.rows),
    route.slot,
    route.shuffle,
    JSON.parse(JSON.stringify(route.snapshot(true))),
  )
const edit = (route, from, to) => {
  const result = moveQueue(route.rows, route.slot, from, to)
  return route.rebase(result.queue, result.index, result.source)
}
const add = (route, rows, radio = false) => {
  const change = insertBatch(route.rows, route.slot, rows, { radio })
  const next = route.rebase(change.queue, route.slot, change.source)
  for (let i = change.start; i < change.end; i++) next.prioritize(i)
  return next
}

for (let active = 0; active < original.length; active++) {
  for (let from = 0; from < original.length; from++) {
    for (let to = -1; to < original.length; to++) {
      if (from === to || (from === active && to < 0)) continue
      const before = new QueueOrder(original, active, true)
      const after = edit(before, from, to < 0 ? null : to)
      const slots = [0, 1, 2, 3]
      const [moved] = slots.splice(from, 1)
      if (to >= 0) slots.splice(to, 0, moved)
      for (const route of [after, restore(after)]) {
        assert.deepEqual([...route.ids], slots)
        assert.equal(route.ids[route.slot], active)
        assert.equal(route.rows[route.slot].id, original[active].id)
      }
    }
  }
}
const copy = new QueueOrder(original, 2, true)
const bad = { ...copy.snapshot(), ids: [0, 2, 0, 2], forward: [3] }
assert.equal(new QueueOrder(original, 2, true, bad).forward.length, 0)
assert.equal(new QueueOrder([b, a, a, c], 2, true, copy.snapshot(true)).wave, undefined)
assert.equal(new QueueOrder(original, 1, true, copy.snapshot(true)).wave, undefined)
assert.equal(restore(copy).wave, true)
console.log('PASS stable occurrences, every move/removal, restart and stale snapshots')

for (let n = 1; n <= 36; n++) {
  const rows = Array.from({ length: n }, (_, i) => row(i))
  const order = new QueueOrder(rows, n - 1, true)
  for (let cycle = 0; cycle < 3; cycle++) {
    const played = new Set([order.slot])
    if (n > 2) {
      const manual = (order.slot + 2) % n
      order.select(manual)
      played.add(manual)
    }
    while (played.size < n) {
      const slot = order.next()
      assert.equal(order.next(), slot, 'preview and playback agree')
      assert.equal(restore(order).next(), slot, 'same order after restart')
      assert(!played.has(slot) && slot >= 0)
      const from = order.slot
      order.select(slot, 'next')
      assert.equal(order.previous(), from)
      order.select(order.previous(), 'back')
      assert.equal(order.next(), slot)
      assert.equal(restore(order).next(), slot)
      order.select(order.next(), 'next')
      played.add(slot)
    }
    assert.equal(order.next(), -1)
    assert.equal(order.next(2, true), order.slot)
    const again = order.next(1)
    assert.equal(again, order.next(1))
    if (n > 1) assert.notEqual(again, order.slot)
    order.select(again, 'next')
  }
}
console.log(
  'PASS strict shuffle cycles, manual jumps, previous/forward, repeat and deterministic preparation',
)

const skipped = new QueueOrder([a, b, c], 0, true)
skipped.select(1, 'next', true)
const resumed = restore(skipped)
resumed.select(2, 'next', true)
resumed.heard = true
assert.equal(resumed.previous(), 0, 'aborted stream requests are not played tracks')
const pendingBlock = add(new QueueOrder([a, b], 0, true), [c, a])
pendingBlock.select(1, 'next')
pendingBlock.select(0, 'back')
assert.equal(pendingBlock.next(), 1, 'Back then Next follows the same manual row')
pendingBlock.prioritize(3)
assert.equal(pendingBlock.next(), 2)

let route = new QueueOrder(original, 2, true)
route.select(0)
route = add(route, [a, b, c])
const first = route.next()
assert.equal(route.rows[first].queuedByHand, true)
route = add(route, [row(100), row(101)], true)
assert.equal(route.next(), first, 'radio must not replace a manual insertion')
for (const id of ['10', '11', '12', '100', '101']) {
  const slot = route.next()
  assert.equal(route.rows[slot].id, id)
  assert.equal(restore(route).next(), slot)
  route.select(slot, 'next')
}
const prior = route.previous()
route.select(prior, 'back')
const onlyPast = route.clear()
assert.equal(onlyPast.next(), -1)
assert.equal(onlyPast.rows[onlyPast.slot].id, '100')
const hand = add(new QueueOrder([a, b, c], 0, false), [a])
const without = add(hand, [row(41), row(42)], true).clear(true)
assert.deepEqual(without.rows, hand.rows)
assert.equal(without.next(), 1)
assert.deepEqual(new QueueOrder(original, 2, false).clear().rows, [a, b, a])
const byHand = { ...b, queuedByHand: true }
let wave = new QueueOrder([a, byHand], 1, false)
for (let i = 0; i < 1800; i++) {
  const next = continueQueue(wave.rows, wave.slot, [row(i + 100)], 'wave', false)
  wave = wave.rebase(next.queue, next.previousSlot, next.source)
  wave.select(next.index, 'next')
  assert(wave.rows.length <= 201)
  assert.equal(wave.rows[1], byHand)
  assert.equal(wave.ids[1], 1)
}
console.log('PASS manual priority, album and radio blocks, clear upcoming/suggestions and 1,800 wave steps')

assert.equal(playbackFailure(Error('network error'), b), 'offline')
assert.equal(playbackFailure(Error('any'), b, { code: 2 }), 'offline')
assert.equal(playbackFailure(Error('404'), b), 'unavailable')
assert.equal(playbackFailure(Error('404'), { file: 'private' }), 'missing')
assert.equal(playbackFailure(Error('device missing'), b), 'deviceError')
assert.equal(playbackFailure(Error('401'), b), 'login')
assert.equal(failureAction('offline', 0, 0, true), 'retry')
assert.equal(failureAction('offline', 3, 0, true), 'stop')
assert.equal(failureAction('missing', 0, 0, false), 'stop')
assert.equal(failureAction('missing', 0, 0, true), 'skip')
assert.equal(failureAction('unavailable', 0, 2, true), 'limit')
assert.equal(failureAction('deviceError', 0, 0, true), 'stop')
const controller = new AbortController()
const { signal } = controller
let child
await assert.rejects(
  bounded(
    signal,
    (s) => {
      child = s
      return new Promise(() => {})
    },
    2,
  ),
  { name: 'TimeoutError' },
)
assert(child.aborted)
const pending = bounded(signal, () => new Promise(() => {}))
const delay = retryWait(signal, 1000)
controller.abort()
await assert.rejects(pending, { name: 'AbortError' })
await assert.rejects(delay, { name: 'AbortError' })
const shared = shareMoment(b, 61.2, '')
assert.equal(shared.link, 'https://music.yandex.ru/track/11')
assert(shared.text.includes('1:01'))
for (const title of [
  'C:\\Music\\song.mp3',
  '/home/secret/song',
  'https://evil.invalid/?token=test',
  'folder/audio',
]) {
  const result = shareMoment({ id: '12', file: 'private', title, artist: 'Artist\nName' }, 45, 'file')
  assert.equal(result.link, '')
  assert.equal(result.text, 'Artist Name · 0:45')
}
assert(shareMoment({ ...a, title: 'x'.repeat(500), artist: 'y'.repeat(500) }, 123, '').text.length <= 512)
selectLanguage('en')
assert.equal(queueText('retry'), 'Retry')
selectLanguage('ru')
assert.equal(queueText('retry'), 'Повторить')
console.log('PASS timeout, cancellation, bounded recovery, device/login errors, clipboard privacy and labels')

const large = Array.from({ length: 100000 }, (_, i) => row(i))
const start = performance.now()
const plan = new QueueOrder(large, 85032, true)
const seen = new Set([plan.slot])
while (seen.size < large.length) {
  const slot = plan.next()
  assert(slot >= 0 && !seen.has(slot))
  plan.select(slot, 'next')
  seen.add(slot)
}
assert.equal(plan.next(), -1)
const size = JSON.stringify(plan.snapshot()).length
assert(size < 75000, 'checkpoint does not store another copy of the queue')
console.log(
  'PASS 100,000 unique shuffle steps in',
  Math.round(performance.now() - start),
  'ms, snapshot bytes',
  size,
)
