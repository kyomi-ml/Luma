// Local-only benchmark. There is deliberately no command-line option for a URL,
// existing profile or credentials. All requests use an ephemeral loopback port.
import assert from 'node:assert/strict'
import { testCloud } from './test-helpers.mjs'
import { MiB } from './input.mjs'

const large = process.argv[2] === '--large'
assert(process.argv.length === (large ? 3 : 2), 'Usage: node cloud/check-load.mjs [--large]')
const records = large ? 100000 : 5000
const rounds = large ? 3 : 8
const readers = large ? 2 : 4
const app = await testCloud({ maxState: 16 * MiB })
try {
  const account = '312'
  const writer = await app.login(account, 'Fixture writer')
  const listeners = []
  for (let i = 0; i < readers; i++) listeners.push(await app.login(account, 'Fixture reader ' + i))
  const tracks = Array.from({ length: records }, (_, i) => ({
    id: String(i + 1), title: 'Sample ' + i, artist: 'Local', seconds: 180,
  }))
  const data = {
    playlists: [{ id: 'list', title: 'Synthetic', tracks }],
    queue: [tracks[0], tracks.at(-1), tracks[0]], position: 2, time: 0,
  }
  const bytes = Buffer.byteLength(JSON.stringify(data))
  const send = (revision) =>
    app.api('/state', 'PUT', { revision, data: { ...data, time: revision } }, writer.token)
  await send(0)
  const copy = await app.api('/backups', 'POST', {}, writer.token)
  const samples = { read: [], write: [] }
  let peakRss = 0
  async function measure(kind, request, minRevision) {
    const start = performance.now()
    const result = await request()
    samples[kind].push(performance.now() - start)
    assert(result.revision === minRevision || result.revision === minRevision + 1)
    assert.equal(result.data.time, result.revision - 1)
    assert.equal(result.data.position, 2)
    assert.equal(result.data.playlists[0].tracks.length, records)
    assert.equal(result.data.playlists[0].tracks.at(-1).id, String(records))
    peakRss = Math.max(peakRss, process.memoryUsage.rss())
    return result.revision
  }

  const start = performance.now()
  for (let revision = 1; revision <= rounds; revision++) {
    const [saved] = await Promise.all([
      measure('write', () => send(revision), revision),
      ...listeners.map(({ token }) =>
        measure('read', () => app.api('/state', 'GET', undefined, token), revision)),
    ])
    assert.equal(saved, revision + 1)
  }
  const elapsedMs = Math.round(performance.now() - start)
  const latest = await app.api('/state', 'GET', undefined, listeners[0].token)
  assert.equal(latest.revision, rounds + 1)
  await app.api('/backups/' + copy.id + '/restore', 'POST', { revision: latest.revision }, writer.token)
  const restored = await app.api('/state', 'GET', undefined, listeners[0].token)
  assert.equal(restored.revision, latest.revision + 1)
  assert.equal(restored.data.time, 0)
  assert.equal(restored.data.playlists[0].tracks.length, records)

  function summarize(durations) {
    durations.sort((a, b) => a - b)
    const p = (fraction) => Math.round(durations[Math.ceil(durations.length * fraction) - 1])
    return { count: durations.length, p50Ms: p(0.5), p95Ms: p(0.95), maxMs: p(1) }
  }
  console.log(JSON.stringify({
    ok: true, mode: 'loopback', records, bytes, readers, rounds, elapsedMs,
    sampledRssMiB: Math.round(peakRss / MiB),
    read: summarize(samples.read), write: summarize(samples.write),
    restore: 'verified',
  }))
} finally {
  await app.close()
}
