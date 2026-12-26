import assert from 'node:assert/strict'
import { timedMix } from '../src/mix.mjs'
const t = (id, artist, seconds) => ({ id, artist, seconds })
const a = t(1, 'A', 230),
  b = t(2, 'A', 220),
  c = t(3, 'C', 200)
const result = timedMix([a, b, a, c, t(4, 'D', NaN), t(5, 'X', 5000), t(6, 'B', -10)], 15, () => 0.999)
assert.deepEqual(result.rows, [a, c, b])
assert.equal(result.seconds, 650)
assert.deepEqual(timedMix([b], 1).rows, [])
for (const minutes of [15, 30, 45, 60, 90]) {
  const pool = Array.from({ length: 500 }, (_, i) => t(i + 1, i % 10, 60 + i))
  const { rows, seconds } = timedMix(pool, minutes)
  assert(seconds <= minutes * 60 && seconds === rows.reduce((s, t) => s + t.seconds, 0))
  assert.equal(new Set(rows.map((t) => t.id)).size, rows.length)
}
console.log('PASS timed mixes, duplicates, artist rotation and invalid duration')
