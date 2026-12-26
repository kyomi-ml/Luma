// Isolated smoke test. Never imports a live profile or contacts an identity provider.
import assert from 'node:assert/strict'
import { silence, testCloud } from './test-helpers.mjs'
import { digest } from './store.mjs'

assert(Number(process.versions.node.split('.')[0]) >= 24, 'Use Node.js 24+')
const app = await testCloud()
try {
  const health = await fetch(new URL('/healthz', app.base))
  assert.equal(health.status, 200)
  assert.deepEqual(await health.json(), { ok: true })
  const first = await app.login('100', 'Device A')
  const second = await app.login('100', 'Device B')
  const { api } = app
  const queue = [{ id: 'sample', title: 'Smoke', seconds: 120 }]
  await api(
    '/state',
    'PUT',
    { revision: 0, data: { playlists: [], queue, position: 0, time: 31 } },
    first.token,
  )
  const updated = await api('/state', 'GET', undefined, second.token)
  assert.equal(updated.data.time, 31)
  const snapshot = await api('/backups', 'POST', {}, first.token)
  assert.equal(snapshot.revision, 1)
  await api('/devices/' + first.deviceId, 'DELETE', undefined, second.token)
  await api('/me', 'GET', undefined, first.token, 401)
  const sample = silence()
  const meta = { id: digest(sample), title: 'Format check', size: sample.length }
  await api('/uploads', 'POST', meta, second.token)
  await api('/uploads/' + meta.id, 'PATCH', sample, second.token, 200, { 'Upload-Offset': '0' })
  const result = await app.request('/files/' + meta.id, 'GET', undefined, second.token, {
    Range: 'bytes=0-3',
  })
  assert.equal(result.status, 206)
  assert.equal(await result.text(), 'RIFF')
} finally {
  await app.close()
}
console.log(JSON.stringify({ ok: true, smoke: 'noctlume', identity: 'test-double' }))
