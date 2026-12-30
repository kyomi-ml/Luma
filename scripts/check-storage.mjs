import manifest from '../package.json' with { type: 'json' }
import { createListening } from '../src/listening.mjs'
import { createWriter, legacyState } from '../src/storage.mjs'
import { checkVersion } from '../desktop/phone.mjs'
import { mkdtempSync, rmSync, rmdirSync, writeFileSync } from 'node:fs'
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
const retired = { id: 'sp-7', file: 'clip' }
const playback = { service: 'obsolete', position: 0, resume: { id: 'sp-7', time: 45 } }
const kept = legacyState(legacy({ ...playback, queue: [retired, a] }))
assert.deepEqual(kept.state.resume, { id: 'local-clip', time: 45 })
assert.equal(kept.warning, '')
const removed = legacyState(legacy({ ...playback, queue: [{ id: retired.id }, a] }))
assert.equal(removed.state.resume, null)
assert.ok(removed.warning)
assert.throws(() => legacyState(legacy({ lists: [{ id: 'p' }, 42] })), /lists/)
const malformed = legacy({ ...playback, lists: [{ id: 'p', tracks: [a] }, 42] })
const originalLists = malformed.getItem('lists')
assert.throws(() => legacyState(malformed), /Исходные данные сохранены/)
assert.equal(malformed.getItem('lists'), originalLists)
assert.equal(malformed.getItem('service'), '"obsolete"')

const writes = []
let openGate
const gate = new Promise((resolve) => {
  openGate = resolve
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
openGate()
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
console.log('PASS legacy import, resume, serial writes and retry')

// Old installs can leave higher-numbered executables beside the installed player.
// Only the MSI in a complete public release may drive an update notification.
const dir = mkdtempSync('.cache/updates-')
const siblings = [
  'nosociety-99.0.1-Portable.exe',
  'noctlume-99.0.2-Portable.exe',
  'noctlume-99.0.3-Offline.exe',
]
const previous = process.env.NOSOCIETY_PORTABLE
const originalFetch = globalThis.fetch
const sha256 = 'a'.repeat(64)
function release(version) {
  const name = 'Luma-' + version + '-x64.msi'
  return {
    tag_name: 'v' + version,
    draft: false,
    prerelease: false,
    assets: [
      {
        name,
        state: 'uploaded',
        size: 12345,
        digest: 'sha256:' + sha256,
        browser_download_url:
          'https://github.com/kyomi-ml/Luma/releases/download/v' + version + '/' + name,
      },
    ],
  }
}
try {
  for (const name of siblings) writeFileSync(join(dir, name), '')
  process.env.NOSOCIETY_PORTABLE = join(dir, 'noctlume.exe')
  const latest = Number(manifest.version.split('.')[0]) + 1 + '.0.0'
  let response = release(latest)
  let requests = 0
  let status = 200
  globalThis.fetch = async (url, opts) => {
    requests++
    assert.equal(url, 'https://api.github.com/repos/kyomi-ml/Luma/releases/latest')
    assert.equal(opts.redirect, 'error')
    assert.ok(opts.signal)
    return Response.json(response, { status })
  }
  await assert.rejects(checkVersion('other/owner'))
  assert.equal(requests, 0)
  const found = { latest, update: true, size: 12345, sha256 }
  assert.deepEqual(await Promise.all([checkVersion('kyomi-ml/noctlume'), checkVersion('kyomi-ml/Luma')]), [found, found])
  assert.equal(requests, 1)
  response = release(manifest.version)
  assert.deepEqual(await checkVersion(), { ...found, latest: manifest.version, update: false })
  response = release('0.1.0')
  assert.deepEqual(await checkVersion(), { latest: manifest.version, update: false })
  for (const mismatch of [
    { draft: true },
    { prerelease: true },
    { tag_name: 'v256.0.0' },
    { tag_name: 'v3.0.1-rc1' },
    { tag_name: 'v03.0.1' },
    { tag_name: ['v3.0.1'] },
  ]) {
    response = { ...release(latest), ...mismatch }
    await assert.rejects(checkVersion(), /проверить обновления/)
  }
  for (const mismatch of [
    { state: 'starter' },
    { digest: null },
    { size: 0 },
    { name: siblings[0] },
    { browser_download_url: 'https://example.invalid/other.msi' },
  ]) {
    response = release(latest)
    Object.assign(response.assets[0], mismatch)
    await assert.rejects(checkVersion(), /MSI/)
  }
  status = 429
  await assert.rejects(checkVersion(), /ограничил/)
  globalThis.fetch = async () => {
    throw Error('internal stack')
  }
  await assert.rejects(checkVersion(), /подключение к GitHub/)
  console.log(
    'PASS MSI release identity, digest, deduplication, no downgrade, sibling EXEs ignored and error handling',
  )
} finally {
  globalThis.fetch = originalFetch
  if (previous == null) delete process.env.NOSOCIETY_PORTABLE
  else process.env.NOSOCIETY_PORTABLE = previous
  for (const name of siblings) rmSync(join(dir, name), { force: true })
  rmdirSync(dir)
}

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
