import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { readdir, readFile, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { test } from 'node:test'
import { testCloud, silence } from './test-helpers.mjs'
import { digest } from './store.mjs'

const admin = fileURLToPath(new URL('./admin.mjs', import.meta.url))
function run(dir, args, expected = 0, limits = {}) {
  const result = spawnSync(process.execPath, [admin, ...args], {
    windowsHide: true,
    timeout: 20000,
    encoding: 'utf8',
    env: {
      SystemRoot: process.env.SystemRoot,
      TMP: process.env.TMP,
      TEMP: process.env.TEMP,
      TMPDIR: process.env.TMPDIR,
      NOCTLUME_DATA: dir,
      NOCTLUME_RESERVE_MIB: '1',
      NOCTLUME_STATE_MIB: '1',
      ...limits,
    },
  })
  assert.equal(result.status, expected, result.stderr)
  const output = result.stderr + result.stdout
  assert(!output.includes(dir))
  assert.doesNotMatch(output, /127\.0\.0\.1|private-title|Fixture|private-device|395170165|[a-f0-9]{64}/)
  return expected === 1 ? result.stderr : JSON.parse(result.stdout)
}

async function fixture(t) {
  const app = await testCloud()
  t.after(() => app.close())
  const uid = '395170165'
  const { token } = await app.login(uid, 'private-device')
  const audio = silence()
  const file = { id: digest(audio), title: 'private-title', size: audio.length }
  await app.api('/uploads', 'POST', file, token)
  await app.api('/uploads/' + file.id, 'PATCH', audio, token, 200, { 'Upload-Offset': '0' })
  const track = { id: 'personal-' + file.id, title: file.title, fileId: file.id }
  const state = { queue: [track, track], playlists: [], position: 1, time: 0.25 }
  await app.api('/state', 'PUT', { revision: 0, data: state }, token)
  await app.api('/backups', 'POST', {}, token)
  await app.api('/state', 'PUT', { revision: 1, data: { queue: [], playlists: [] } }, token)
  await app.api('/files/' + file.id, 'DELETE', undefined, token)
  const pending = { id: digest('pending'), title: 'partial', size: 1024 }
  await app.api('/uploads', 'POST', pending, token)
  await app.api('/uploads/' + pending.id, 'PATCH', audio.subarray(0, 100), token, 200, { 'Upload-Offset': '0' })
  return { app, token, audio, archived: join(app.dir, 'audio', uid, file.id) }
}

test('Диагностика обезличена и учитывает архивы, незавершённые файлы и запас диска', async (t) => {
  const { app, audio, token } = await fixture(t)
  const before = await app.api('/state', 'GET', undefined, token)
  const status = run(app.dir, ['status'])
  assert.equal(status.ok, true)
  assert.equal(status.accounts, 1)
  assert.equal(status.activeSessions, 1)
  assert.equal(status.snapshots, 1)
  assert.equal(status.files.archived, 1)
  assert.equal(status.files.pending, 1)
  assert.equal(status.files.ready, 0)
  assert.equal(status.storage.allocatedBytes, audio.length + 1024)
  assert.equal(status.storage.writtenBytes, audio.length + 100)
  assert(status.storage.freeBytes > 0)
  assert.equal(status.storage.reserveBytes, 1024 ** 2)
  assert.equal(status.storage.limitBytes, 102400 * 1024 ** 2)
  const full = run(app.dir, ['status'], 2, { NOCTLUME_RESERVE_MIB: String(2 ** 30) })
  assert.equal(full.ok, false)
  assert(full.alerts.includes('storage_reserve'))
  assert.deepEqual(await app.api('/state', 'GET', undefined, token), before)
  const absent = join(app.dir, 'absent')
  run(absent, ['status'], 1)
  await assert.rejects(readdir(absent), { code: 'ENOENT' })
})

test('Проверочное восстановление использует копию, проверяет архивное аудио и не изменяет источник', async (t) => {
  const { app, audio, archived } = await fixture(t)
  const active = app.dir + '-unused'
  run(app.dir, ['verify-backup', app.dir], 1)
  await app.closeServerOnly()
  const db = join(app.dir, 'cloud.sqlite3')
  const before = digest(await readFile(db))
  const names = await readdir(app.dir)
  const report = run(active, ['verify-backup', app.dir])
  assert.equal(report.ok, true)
  assert.equal(report.restoredProfiles, 1)
  assert.equal(report.snapshots, 1)
  assert.equal(report.verifiedFiles, 1)
  assert.equal(report.verifiedBytes, audio.length)
  assert.equal(report.pendingBytes, 100)
  assert.equal(digest(await readFile(db)), before)
  assert.deepEqual(await readdir(app.dir), names)
  assert.deepEqual(await readFile(archived), audio)
  const damaged = Buffer.from(audio)
  damaged[70] ^= 1
  await writeFile(archived, damaged)
  run(active, ['verify-backup', app.dir], 1)
  assert.deepEqual(await readFile(archived), damaged)
  assert.equal(digest(await readFile(db)), before)
  await assert.rejects(readdir(active), { code: 'ENOENT' })
})

test('При заполнении лимита 20 снимков место освобождается только во временной копии', async (t) => {
  const { app, token } = await fixture(t)
  for (let n = 1; n < 20; n++) await app.api('/backups', 'POST', {}, token)
  await app.closeServerOnly()
  const expected = digest(await readFile(join(app.dir, 'cloud.sqlite3')))
  const active = app.dir + '-unused'
  const full = run(active, ['verify-backup', app.dir])
  assert.equal(full.restoredProfiles, 1)
  assert.equal(full.snapshots, 20)
  assert.equal(digest(await readFile(join(app.dir, 'cloud.sqlite3'))), expected)
  run(active, ['verify-backup', app.dir], 1, { NOCTLUME_RESERVE_MIB: String(2 ** 30) })
  assert.equal(digest(await readFile(join(app.dir, 'cloud.sqlite3'))), expected)
})
