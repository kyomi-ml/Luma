import assert from 'node:assert/strict'
import {
  artistReleases,
  createDiscovery,
  discoveryKey,
  discoveryOptions,
  excludeTrack,
  historyFinds,
  previewStart,
  seedOptions,
  uniqueReleases,
  wheelGesture,
} from '../src/discoveryPlan.mjs'

const row = (id) => ({ id: String(id), title: 'Row ' + id, artist: 'Example', seconds: 180 })
const file = (id) => ({ ...row(id), id: 'local-' + id, file: String(id) })
const a = row(10),
  b = row(11),
  c = row(12)
const controller = new AbortController()
const { signal } = controller
const deck = (data = {}) =>
  createDiscovery({
    files: [],
    chart: [a],
    account: null,
    journal: [],
    ...data,
  })
assert.equal(discoveryKey(a), discoveryKey(file(10)))
assert.equal(discoveryKey(a), discoveryKey({ ...a, title: 'ROW 10 (Explicit)' }))
assert.equal(discoveryKey(a), discoveryKey({ ...a, version: 'Clean' }))
assert.notEqual(discoveryKey(a), discoveryKey({ ...a, title: 'Row 10 (Live)' }))
assert.notEqual(discoveryKey(a), discoveryKey({ ...a, version: 'Club Remix' }))
assert.equal(
  discoveryKey({ ...a, version: 'Club Remix' }),
  discoveryKey({ ...a, title: 'Row 10 (Club Remix)' }),
)
assert.equal(previewStart(200), 64)
assert.equal(previewStart(500), 75)
assert.equal(previewStart(10), 0)
assert.equal(previewStart(180, { first: 68, last: 177 }), 68)
assert.equal(previewStart(180, { first: 0, last: 42 }), 34)
const wheel = wheelGesture()
assert.deepEqual(
  [4, 10, 15, 70, 18, 8, 2].map((n, i) => wheel(n, i * 36)),
  [0, 0, 1, 0, 0, 0, 0],
)
assert.equal(wheel(-76, 222), -1)
assert.equal(wheel(-72, 254), 0)
assert.equal(wheel(-44, 500), -1)
console.log('PASS editions, fragment offsets, silent boundaries and touchpad inertia')

const opts = excludeTrack(discoveryOptions({ minutes: 3 }), a)
const combined = deck({ options: opts, files: [file(11), file(10), file(12)] })
await combined.more(async (name, id) => {
  assert.deepEqual([name, id], ['similar', a.id])
  return [a, b, b, { ...c, seconds: 181 }, { ...a, version: 'Live' }]
}, signal)
assert.deepEqual(
  combined.items.map((item) => item.track.id),
  ['11', '10', 'local-12'],
)
assert.equal(combined.items[1].track.version, 'Live')
const local = deck({
  options: { source: 'files' },
  account: true,
  files: [file(1), { ...file(2), file: 'cloud-x' }],
})
await local.more(() => assert.fail('offline must not request the catalogue'), signal)
assert.equal(local.items.length, 1)
assert.equal(local.items[0].track.file, '1')
assert(local.complete)
const localSeed = deck({ seeds: [file(10)], files: [file(11), file(12)] })
await localSeed.more(() => assert.fail('never send local keys to the catalogue'), signal)
assert.equal(localSeed.items.length, 2)
const multi = deck({ seeds: [a, b, c, row(13), row(14)] })
let requested = []
await multi.more(async (name, id) => {
  assert.equal(name, 'similar')
  requested.push(id)
  return [row(id + 1), row(id + 2)]
}, signal)
assert.deepEqual(requested, ['10', '11', '12', '13'])
assert.deepEqual(
  multi.items.slice(0, 4).map(({ track }) => track.id),
  ['101', '111', '121', '131'],
)
assert.deepEqual(seedOptions([a, a, file(10), b, { ...b, id: 'music?secret' }]), [a, b])
const noRecent = deck({ journal: [{ ...a, at: Date.now() }], noRepeat: 1 })
await noRecent.more(() => [a, b], signal)
assert.equal(noRecent.items.length, 1)
assert.equal(noRecent.items[0].track, b)
console.log('PASS source and duration, local-only seeds, no repeats, exclusions, four-way interleave')

let release
const asyncDeck = deck()
const pending = asyncDeck.more(
  () =>
    new Promise((resolve) => {
      release = resolve
    }),
  signal,
)
await asyncDeck.more(() => assert.fail('only one metadata page in flight'), signal)
release([b])
await pending
await assert.rejects(
  asyncDeck.more(() => {
    throw Error('offline')
  }, signal),
)
assert.equal(asyncDeck.items[0].track, b)
assert(!asyncDeck.busy)
await asyncDeck.more(() => [c], signal)
assert.deepEqual(
  asyncDeck.items.map((entry) => entry.track),
  [b, c],
)
const interrupted = asyncDeck.more(
  () =>
    new Promise((resolve) => {
      release = resolve
    }),
  signal,
)
controller.abort()
release([row(14)])
await assert.rejects(interrupted, { name: 'AbortError' })
assert.equal(asyncDeck.items.length, 2)
console.log('PASS no concurrent page, retry after outage and stale response cancellation')

const moment = Date.now()
const old = { ...a, at: moment - 40 * 86400000 }
const history = [{ ...a, at: moment }, { ...b, seconds: 720, at: old.at }, old, { ...c, at: old.at }]
const records = [a, a, a, b, b, b, c, c, { ...c, skipped: true }]
assert.deepEqual(historyFinds(history, records, [a], 'missed', true, moment), [history[1]])
assert.deepEqual(historyFinds(history, records, [], 'forgotten', false, moment), [history[1], history[3]])
assert.deepEqual(historyFinds(history, records, [], 'forgotten', true, moment), [history[1]])
assert.deepEqual(historyFinds(history, records, [], 'long', true, moment), [history[1]])
const seen = new Set([a.id])
const news = artistReleases({ title: 'Fixture', known: [Number(b.id)] }, [a, b, c, c], seen, moment)
assert.deepEqual(
  news.fresh.map((entry) => entry.id),
  [c.id],
)
assert.equal(news.fresh[0].foundAt, moment)
assert.equal(artistReleases({ title: 'Second', known: [] }, [c], seen).fresh.length, 0)
assert.equal(artistReleases({ title: 'Fixture', known: news.known }, [a, b, c], new Set()).fresh.length, 0)
const repeated = [a, b, { ...a, id: Number(a.id), title: 'Outdated' }, c, b]
const clean = uniqueReleases(repeated)
assert.deepEqual(clean, [a, b, c])
assert.equal(uniqueReleases(clean), clean)
assert.equal(repeated.length, 5)
console.log('PASS saved release duplicates repaired in place order, newest metadata retained')
console.log('PASS repeated plays, likes, latest known start, one per artist and duplicate releases')

const many = Array.from({ length: 100000 }, (_, i) => ({ ...file(i), seconds: 300 }))
const large = deck({ files: many, options: { source: 'files', minutes: 3 } })
// The Node scanner yields through setImmediate. A zero-delay timer may
// still be waiting for its first millisecond after the entire scan.
let yielded = false
setImmediate(() => {
  yielded = true
})
const start = performance.now()
await large.more(() => assert.fail(), new AbortController().signal)
assert(large.complete)
assert.equal(large.items.length, 0)
assert(yielded, 'The scan did not yield to pending input')
console.log(
  'PASS bounded local scan of 100,000 rows, yielding to input,',
  Math.round(performance.now() - start),
  'ms',
)

const cancel = new AbortController()
const partial = deck({ files: many, options: { source: 'files', minutes: 3 } })
setImmediate(() => cancel.abort())
await assert.rejects(partial.more(() => assert.fail(), cancel.signal), { name: 'AbortError' })
assert(!partial.busy && !partial.complete && !partial.items.length)
console.log('PASS cancellation during a large local scan')
