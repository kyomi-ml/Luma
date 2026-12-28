import assert from 'node:assert/strict'
import { marker } from '../src/analysis.mjs'
import { outputLevel, deviceEq, measureLevel, transitionSeconds, mediaWindow } from '../src/soundPlan.mjs'
import { preferences } from '../src/preferences.mjs'
import { filterMix, timedMix, secondsLeft, replan, deadlineAt } from '../src/mix.mjs'
import { addManual, continuationSource, continueQueue, moveQueue, planContinuation } from '../src/queuePlan.mjs'
import { startsInMonth, dayBounds, monthAt, skipsInPeriod, markSkipped } from '../src/insights.mjs'
import { createListening } from '../src/listening.mjs'

const eq = { bands: 12, gains: Array(12).fill(2) }
const settings = {
  normalize: true,
  adaptiveTransition: true,
  outputs: { a: '', b: '' },
  lastSoundOutput: 'a',
  outputSound: { a: { volume: 0.64, eq }, b: { volume: 0.42 } },
}
assert.equal(outputLevel(settings, { id: 'b' }, 0.64).volume, 0.42)
assert.equal(outputLevel(settings, { id: 'c' }, 0.42).volume, 0.25)
assert.equal(outputLevel(settings, { id: '' }, 0.12).volume, 0.12)
assert.equal(outputLevel(settings, { id: 'a' }, 0.25).volume, 0.64)
assert.deepEqual(outputLevel(settings, { id: 'b' }, 0, 0.5), { volume: 0, beforeMute: 0.42 })
assert.equal(deviceEq(settings.outputSound.a, null), eq)
assert.equal(deviceEq({ eq: { gains: [100] } }, null), null)
assert.deepEqual(preferences(settings, eq, 0).settings, { normalize: true, adaptiveTransition: true })
console.log('PASS safe output switch, reconnect, mute, EQ and portable preferences')

const sample = (v) => new Float32Array(4096).fill(v)
const quiet = measureLevel([sample(0.08), sample(-0.08)])
const loud = measureLevel([sample(0.5), sample(-0.5)])
assert(quiet.gain > 1 && quiet.gain <= 2 && loud.gain < 1)
assert(Math.abs(0.08 * quiet.gain - 0.5 * loud.gain) < 0.00001)
assert.equal(measureLevel([sample(0)], quiet), quiet)
const peak = sample(0.08)
peak[2000] = 1
assert(measureLevel([peak], quiet).gain <= 0.88)
const a = { id: 'a', album: 'A', artist: 'X', seconds: 120, bpm: 120 }
const b = { ...a, id: 'b' }
const c = { ...a, id: 'c', album: 'B' }
assert.equal(transitionSeconds({ ...settings, fade: 4, gapless: true, autoDJ: true }, a, b), 0)
assert.equal(transitionSeconds({}, a, c), 0)
// Old beat-matching flags in stored profiles must no longer override manual fades.
assert.equal(transitionSeconds({ autoDJ: true }, a, c), 0)
assert.equal(transitionSeconds({ autoDJ: true, fade: 3 }, a, c), 3)
assert.equal(transitionSeconds(settings, a, c), 4)
assert.equal(transitionSeconds(settings, a, { ...c, bpm: 80 }), 1)
assert.equal(transitionSeconds({ fade: 8 }, a, { ...c, seconds: 9 }), 3)
console.log(
  'PASS synthetic quiet/loud stereo level, peak and silence gates, same-album and tempo transitions',
)

const long = Array.from({ length: 220 }, (_, i) => ({ ...a, id: String(i + 1) }))
const manual = addManual(long, 200, long[200], true)
assert.equal(manual[201].id, manual[200].id)
assert.equal(manual[201].queuedByHand, true)
const retained = continueQueue(manual, 200, [b], 'similar')
assert.equal(retained.queue, manual)
assert.equal(retained.index, 201)
const appended = continueQueue(manual, 220, [b, c], 'wave')
assert.deepEqual(appended.queue.slice(0, 221), manual)
assert.equal(appended.queue[221].suggestion, 'wave')
assert.equal(moveQueue(appended.queue, 220, 221, null).queue.length, 221)
assert.equal(moveQueue(appended.queue, 200, 221, 201).queue[201].suggestion, undefined)
assert.equal(moveQueue(manual, 201, 200, null).index, 200)
assert.equal(moveQueue(manual, 201, 201, null), null)
assert.equal(continueQueue([a], 0, [a], 'similar'), null)
console.log('PASS manual duplicates, pending edits, recommendation source, dismissal and queue retention')

const local = { id: 'local-1', file: '1', title: 'Finale', artist: 'X', genre: 'Jazz' }
const own = { ...local, id: 'local-2', file: '2', title: 'Other album' }
const jazz = { ...own, id: 'local-3', file: '3', artist: 'Y', title: 'Quartet' }
const rock = { ...jazz, id: 'local-4', file: '4', genre: 'Rock', title: 'Encore' }
const enabled = { autoplay: true }
const calls = []
const request = {
  active: local,
  queue: [local],
  files: [
    rock, jazz, own, local, a,
    { ...own, id: 'missing', unavailable: true },
    { ...own, id: 'personal-1', file: 'cloud-1' },
  ],
  journal: [],
  chart: [c],
  recommend: async (...args) => {
    calls.push(args)
    return [b]
  },
}
const afterAlbum = (settings, patch = {}) =>
  planContinuation({ ...request, source: continuationSource(local, settings), ...patch })
assert.equal(continuationSource(local, enabled), 'library')
for (const localContinuation of ['stop', 'library', 'catalog']) {
  const stored = preferences({ ...enabled, localContinuation }, eq, 0).settings
  assert.equal(continuationSource(local, stored), localContinuation)
  assert.equal(continuationSource(local, { ...stored, autoplay: false }), 'stop')
}
assert.equal(continuationSource(local, { ...enabled, localContinuation: 'invalid' }), 'library')
assert.equal(continuationSource({ id: 'local-old' }, enabled, true), 'library')
assert.deepEqual(await afterAlbum(enabled), { reason: 'library', rows: [own, jazz, rock] })
assert.deepEqual((await afterAlbum(enabled, { queue: [jazz, own, rock, local] })).rows, [])
assert.deepEqual((await afterAlbum(enabled, { files: [] })).rows, [])
assert.deepEqual(
  (await afterAlbum(enabled, { days: 1, journal: [{ ...own, at: Date.now() }] })).rows,
  [jazz, rock],
)
assert.deepEqual((await afterAlbum({ ...enabled, localContinuation: 'stop' })).rows, [])
assert.deepEqual((await afterAlbum({ autoplay: false, localContinuation: 'catalog' })).rows, [])
assert.deepEqual(await afterAlbum({ ...enabled, localContinuation: 'catalog' }), {
  reason: 'catalog',
  rows: [c],
})
assert.deepEqual(calls, [])
assert.equal(continuationSource(a, { ...enabled, localContinuation: 'stop' }), 'similar')
assert.equal(continuationSource(a, enabled, true), 'wave')
assert.deepEqual(await planContinuation({ ...request, active: a, source: 'similar' }), {
  reason: 'similar',
  rows: [b],
})
assert.deepEqual(calls, [['similar', a.id]])
assert.deepEqual(
  await planContinuation({ ...request, active: a, source: 'wave', recommend: async () => [] }),
  { reason: 'chart', rows: [c] },
)
console.log('PASS local queue isolation, explicit catalog, master switch, no-repeat and online continuation')

const pool = Array.from({ length: 30 }, (_, i) => ({
  id: String(i + 1),
  artist: 'Artist ' + (i % 3),
  seconds: 180,
  genre: 'Ambient',
  bpm: 80,
}))
const filtered = filterMix([...pool, { ...a, genre: 'Rock' }], {
  mood: 'Спокойное',
  genre: 'Ambient',
  minBpm: 70,
  maxBpm: 95,
  maxMinutes: 3,
})
assert.equal(filtered.rows.length, 30)
assert.equal(timedMix(filtered.rows, 30).seconds, 1800)
const scarce = filterMix(pool, { maxBpm: 70 })
assert.equal(scarce.rows.length, 0)
assert.match(scarce.hint, /BPM/)
const info = { [marker(a)]: { first: 2, last: 118, intro: 10, outro: 110, bpm: 72 } }
assert.deepEqual(mediaWindow(a, { skipSilence: true, rate: 2 }, info), { start: 2, end: 118, seconds: 58 })
assert.equal(secondsLeft([a, b], { trimLong: true, rate: 2, fade: 3 }, info), 107)
assert.equal(secondsLeft([a, b], { trimLong: true, rate: 2, fade: 3 }, info, 30), 97)
assert.equal(
  timedMix([a, b], 2, null, { settings: { trimLong: true, rate: 2, fade: 3 }, analyses: info }).seconds,
  107,
)
assert.equal(timedMix([a, b], 3.9, null, { nearest: true }).seconds, 240)
assert.equal(
  timedMix([{ ...a, seconds: 210 }, { ...b, seconds: 180 }, c], 5, null, { nearest: true }).seconds,
  300,
)
assert.equal(timedMix([a], 0.8, null, { nearest: true }).seconds, 120)
console.log('PASS calm 30-minute mix, shortages, silence, overlap, speed and nearest whole-track end')

const start = +new Date(2027, 4, 10, 18, 20)
const end = deadlineAt('19:00', start)
assert.equal(end - start, 2400000)
assert.equal(new Date(deadlineAt('17:00', start)).getDate(), 11)
assert.equal(deadlineAt('25:00', start), null)
const tracks = pool.map((t) => ({ ...t, seconds: 240 }))
const first = timedMix(tracks, 40, null).rows
assert.equal(first.length, 10)
const goal = { end, pool: tracks }
const resumed = replan(goal, first, 0, {}, null, 0, 240, start + 4 * 60000)
assert.equal(resumed[0], first[0])
assert.equal(resumed.length, 9)
const fast = replan(goal, resumed, 0, { rate: 2 }, null, 0, 240, start + 4 * 60000)
assert.equal(fast[0], first[0])
assert.equal(fast.length, 18)
assert.equal(secondsLeft(fast, { rate: 2 }), 36 * 60)
assert.deepEqual(replan(goal, first, 1, {}, null, 90, 240, end + 1), first.slice(0, 2))
console.log('PASS 18:20 to 19:00, four-minute pause, 2x rate and expired deadline')

const old = { at: +new Date(2027, 11, 31, 23, 59, 59) }
const current = { at: old.at + 1000, skipped: false }
const repeat = { ...current }
const journal = [repeat, current, old]
const marked = markSkipped(journal, repeat)
assert.equal(marked[0].skipped, true)
assert.equal(marked[1].skipped, false)
assert.equal(markSkipped(marked, repeat), marked)
assert.equal(dayBounds(old.at).to, dayBounds(current.at).from)
assert.equal(monthAt(old.at, 1), monthAt(current.at))
assert.equal(startsInMonth(marked, old.at).at(-1).count, 1)
assert.equal(startsInMonth(marked, current.at)[0].count, 2)
assert.deepEqual(skipsInPeriod(marked, dayBounds(old.at)), { measured: 0, skipped: 0 })
assert.deepEqual(skipsInPeriod(marked, dayBounds(current.at)), { measured: 2, skipped: 1 })
let tick = 0
const intervals = {}
const listening = createListening(
  (patch) => Object.assign(intervals, patch.listening),
  () => tick,
)
listening.begin('test', 'file')
tick += 300
listening.pause()
tick += 90000
listening.resume()
tick += 700
listening.end()
tick += 60000
listening.resume()
listening.save()
assert.deepEqual(
  Object.values(intervals).map((x) => x.played),
  [300, 700],
)
console.log('PASS midnight, new year, legacy starts, repeated plays, skip, pause and private stop')
