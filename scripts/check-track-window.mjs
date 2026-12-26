import assert from 'node:assert/strict'
import { keyboardSlot, trackRange, trackSlot } from '../src/trackRange.mjs'

assert.deepEqual(trackRange(0, 0, 100, 56), { start: 0, end: 0 })
let windows = 0
for (const count of [100, 101, 1900, 100000, 250000]) {
  for (const height of [120, 600, 960, 2160]) {
    for (const pitch of [56, 64.5, 96]) {
      for (const top of [-1500, -72, 0, 4, 56, 720, count * pitch / 2, count * pitch - height, count * pitch + 20]) {
        const { start, end } = trackRange(count, top, height, pitch)
        assert(start >= 0 && end <= count && end > start)
        assert(end - start <= Math.ceil(height / pitch) + 32)
        const first = Math.max(0, Math.floor(top / pitch))
        const last = Math.min(count, Math.ceil((top + height) / pitch))
        if (first < last) assert(start <= first && end >= last, 'every visible slot is mounted')
        windows++
      }
    }
  }
}
const duplicate = [{ id: 'a' }, { id: 'x' }, { id: 'a' }]
assert.equal(trackSlot(duplicate, { key: 'a', index: 2 }), 2)
assert.equal(trackSlot(duplicate, { key: 'x', index: 2 }), 1)
assert.equal(trackSlot(duplicate, { key: 'removed', index: 200 }), 2)
assert.equal(trackSlot([], { key: 'removed', index: 1 }), -1)
assert.equal(keyboardSlot('Home', 15, 1900, 560, 56), 0)
assert.equal(keyboardSlot('End', 15, 1900, 560, 56), 1899)
assert.equal(keyboardSlot('PageUp', 1, 1900, 560, 56), 0)
assert.equal(keyboardSlot('PageDown', 97, 1900, 560, 56), 107)
assert.equal(keyboardSlot('ArrowDown', 1899, 1900, 560, 56), 1899)
assert.equal(keyboardSlot('ArrowUp', 101, 1900, 560, 56), 100)
assert.equal(keyboardSlot('Enter', 101, 1900, 560, 56), null)
console.log('PASS', windows, 'virtual windows, keyboard boundaries, duplicate IDs and moved anchors')
