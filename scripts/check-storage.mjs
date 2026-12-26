import manifest from '../package.json' with { type: 'json' }
import { createListening } from '../src/listening.mjs'
import { createWriter, legacyState } from '../src/storage.mjs'
import { checkVersion } from '../desktop/phone.mjs'
import { mkdtempSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import assert from 'node:assert/strict'

const legacy = (values) => ({ getItem: (key) => JSON.stringify(values[key]) ?? null })
const a = { id: 'a', title: 'A', artist: 'Test' }
const b = { ...a, id: 'b' }
const profile = {
  queue: [a, b, a],
  position: 2,
  resume: { id: 'a', time: 80 },
  settings: { updates: false },
  volume: 0,
  shuffle: false,
}
assert.deepEqual(legacyState(legacy(profile)).state, profile)
const orphan = legacyState(legacy({ position: 3, resume: { id: 'a', time: 10 } }))
assert(orphan.warning)
assert.equal(orphan.state.position, 0)
assert.equal(orphan.state.resume, null)
assert.equal(legacyState(legacy({ ...profile, resume: { id: 'c', time: 9 } })).state.resume, null)
assert.throws(() => legacyState({ getItem: (key) => (key === 'files' ? '[' : null) }), /files/)
const old = legacy({ ...profile, service: 'obsolete' })
assert.deepEqual(legacyState(old).state.queue, profile.queue)
assert.equal(old.getItem('service'), '"obsolete"')

const writes = []
let release
const gate = new Promise((resolve) => {
  release = resolve
})
let fail = true
const writer = createWriter(
  async (patch) => {
    writes.push(patch)
    await gate
    if (fail) throw Error('disk full')
  },
  () => {},
)
writer.put({ queue: profile.queue, position: 0 })
const pending = writer.flush()
writer.put({ position: 2, resume: profile.resume })
release()
await assert.rejects(pending, /disk full/)
fail = false
await writer.flush()
assert.equal(writes.length, 2)
assert.deepEqual(writes.at(-1), { queue: profile.queue, position: 2, resume: profile.resume })
writer.hold()
writer.put({ position: 1 })
await writer.flush()
assert.equal(writes.length, 2)
await writer.resume()
assert.deepEqual(writes.at(-1), { position: 1 })
const dir = mkdtempSync('.cache/updates-')
process.env.NOSOCIETY_PORTABLE = join(dir, 'nosociety-0.5.1-Portable.exe')
const major = Number(manifest.version.split('.')[0]) + 1
writeFileSync(join(dir, 'nosociety-' + major + '.0.1-Portable.exe'), '')
writeFileSync(join(dir, 'unrelated-99.0.0-Portable.exe'), '')
assert.equal((await checkVersion()).latest, major + '.0.1')
writeFileSync(join(dir, 'noctlume-' + major + '.0.2-Portable.exe'), '')
assert.deepEqual(await checkVersion(), { latest: major + '.0.2', update: true })
console.log('PASS legacy import, resume, serial writes, retry, both Portable names')

assert.throws(() => legacyState(legacy({ volume: 2 })), /громкость/)
assert.throws(() => legacyState(legacy({ trackEq: { a: { gains: [] } } })), /эквалайзер/)
const log = []
let time = 10
const db = createWriter(async (patch) => log.push(patch), assert.fail)
const count = createListening(db.put, () => time)
count.begin('a', 'file')
time += 1200
count.save()
count.pause()
time += 60000
count.resume()
time += 700
count.end()
await db.flush()
const intervals = Object.values(log[0].listening)
assert.deepEqual(
  intervals.map((x) => x.played),
  [1200, 700],
)
assert.equal(intervals[0].id, intervals[1].id)
count.begin('a', 'file')
count.clear()
count.resume()
await db.flush()
assert.deepEqual(log[1], { clearListening: true })
console.log('PASS duration excludes pauses, interval coalescing, history clearing')
