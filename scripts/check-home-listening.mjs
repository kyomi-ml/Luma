import assert from 'node:assert/strict'
import { rememberSense, restoreSense } from '../src/sense.mjs'
import { preferences } from '../src/preferences.mjs'
import { replayWeek, replaySummary } from '../src/replay.mjs'

const file = (id, seconds = 100) => ({
  id: 'local-' + id,
  file: id,
  title: 'Private',
  artist: 'Secret',
  seconds,
})
const a = file('a')
const b = file('b')
const c = file('c')
const indexed = new Map([
  [a.id, a],
  [b.id, b],
  [c.id, c],
])
const mix = { rows: [b, a, c], spec: { query: 'Personal words' } }
const senseLast = rememberSense({}, mix.rows)
assert.deepEqual(senseLast, ['local-b', 'local-a', 'local-c'])
assert.equal(rememberSense({ privateMode: true }, mix.rows), null)
assert.equal(restoreSense({ privateMode: true, senseLast }, indexed), null)
assert.equal(rememberSense({}, [{ ...a, file: 'cloud-private' }]), null)
assert.equal(restoreSense({ senseLast: ['local-a', {}] }, indexed), null)
assert.equal(restoreSense({ senseLast: Array(301).fill(a.id) }, indexed), null)
assert.equal(restoreSense({ senseLast: ['../path'] }, indexed), null)
const eq = { bands: 12, gains: Array(12).fill(0) }
assert(!('senseLast' in preferences({ senseLast }, eq, 0).settings))
assert.deepEqual(restoreSense({ senseLast, rate: 2 }, indexed), { rows: [b, a, c], missing: 0, seconds: 150 })
indexed.set(c.id, { ...c, unavailable: true })
indexed.delete(b.id)
assert.deepEqual(restoreSense({ senseLast }, indexed), { rows: [a], missing: 2, seconds: 100 })
indexed.set(a.id, { ...a, file: 'cloud-private' })
assert.deepEqual(restoreSense({ senseLast }, indexed), { rows: [], missing: 3, seconds: 0 })
console.log(
  'PASS Sense remembers only device IDs, respects privacy, resolves current sources and skips missing tracks',
)

for (const day of [
  [2026, 0, 3],
  [2026, 2, 9],
  [2026, 10, 2],
]) {
  const [year, month, date] = day
  const at = (delta) => +new Date(year, month, date + delta)
  const now = at(0) + 3600000
  const plays = [
    { at: at(-6) - 1, title: 'Too early' },
    { at: at(-6), artist: 'One', title: 'First' },
    { at: at(-3), artist: 'Two', title: 'Middle' },
    { at: at(-2), failed: true },
    { at: at(0) - 1, artist: 'Two', title: 'Last night' },
    { at: at(0), artist: 'One', title: 'Midnight' },
    { at: now, artist: 'Two', title: 'Now' },
    { at: now + 1, artist: 'Future' },
  ]
  const week = replayWeek(plays, now)
  const full = replaySummary(plays, { period: 'Неделя', today: at(0) }, now)
  assert.deepEqual(
    week.days.map((d) => d.from),
    [-6, -5, -4, -3, -2, -1, 0].map(at),
  )
  assert.deepEqual(
    week.days.map((d) => d.starts),
    [1, 0, 0, 1, 0, 1, 2],
  )
  assert.deepEqual(week.bounds, full.bounds)
  assert.equal(week.starts, full.starts)
  assert.equal(week.artist, 'Two')
  assert.equal(replayWeek([], now).artist, '')
}
console.log('PASS Replay week, year and clock changes, future and failed plays, agreement with poster')
