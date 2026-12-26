import manifest from '../package.json' with { type: 'json' }
// Real native rfd selection, SQLite checkpoints and a remount after a disk move.
import assert from 'node:assert/strict'
import { mkdirSync, writeFileSync, renameSync, realpathSync } from 'node:fs'
import { join, resolve, sep } from 'node:path'
import { randomUUID } from 'node:crypto'
import { chooseFolder } from './choose-folder070.mjs'
import { silentWave } from './fixture.mjs'
import { launch } from './host-test.mjs'

const opts = { profile: 'folders-ui-' + randomUUID() }
const base = resolve('.cache/v05/qa-' + opts.profile)
const dir = join(base, 'Домашняя музыка')
const moved = join(base, 'На другом диске')
const nested = join(dir, 'Ночь')
const output = '.cache/qa070'
mkdirSync(output, { recursive: true })
mkdirSync(nested, { recursive: true })
const count = 72
for (let n = 0; n < count; n++) {
  const data = silentWave(1 + (n % 9))
  // Distinguish files of equal duration with a WAV JUNK padding chunk.
  const pad = Buffer.alloc(12)
  pad.write('JUNK')
  pad.writeUInt32LE(4, 4)
  pad.writeUInt32LE(n, 8)
  const wav = Buffer.concat([data, pad])
  wav.writeUInt32LE(wav.length - 8, 4)
  writeFileSync(join(nested, 'Запись ' + String(n + 1).padStart(2, '0') + '.wav'), wav)
}
const call = (p, ...args) => p.evaluate((args) => window.music.call(...args), args)
const files = async (p) => {
  await p.locator('aside').getByRole('radio', { name: 'Мои файлы', exact: true }).click()
  await p.locator('.folderTools').waitFor()
}
const status = (p) => call(p, 'libraryStatus')
const button = (p, name) => p.getByRole('button', { name, exact: typeof name === 'string' })
async function choose(p, pid, folder, mode = 'add') {
  const name = mode === 'add' ? 'Добавить папку' : 'Найти перемещённые'
  await Promise.all([chooseFolder(pid, folder), button(p, name).click()])
  await p.locator('.scanCard').waitFor({ timeout: 15000 })
}
async function waitReview(p) {
  await p.waitForFunction(
    () =>
      document.querySelector('.scanCard [role=status]')?.textContent.includes('Проверка завершена') ||
      document.querySelector('.folderTools [role=alert]'),
    null,
    { timeout: 60000 },
  )
  const error = await p.locator('.folderTools [role=alert]').allTextContents()
  assert.deepEqual(error, [])
  const j = await status(p)
  assert.equal(j.stage, 'review')
  return j
}
async function shot(p, name) {
  await p.locator('.toast').waitFor({ state: 'hidden', timeout: 8500 })
  if (name === 'repair') {
    const session = await p.context().newCDPSession(p)
    await session.send('Emulation.setDeviceMetricsOverride', {
      width: 1330,
      height: 1010,
      deviceScaleFactor: 1,
      mobile: false,
    })
    await p.locator('main').evaluate((el) => {
      el.scrollTop = 0
    })
  }
  await p.mouse.move(640, 65)
  await p.waitForTimeout(500)
  await p.screenshot({ path: output + '/' + name + '.png' })
}
let prev, mid, initial
await launch(async (p, ctx, root, pid) => {
  assert.equal(await p.evaluate(() => window.__TAURI__.app.getVersion()), manifest.version)
  await files(p)
  for (const name of [
    '__folder',
    '__cancelFolder',
    'libraryBegin',
    'libraryWork',
    'libraryCommit',
    'libraryRecord',
  ]) {
    await assert.rejects(call(p, name, {}))
  }
  await choose(p, pid, dir)
  await p.waitForFunction(() => document.querySelector('.scanCard progress')?.value > 0, null, {
    timeout: 30000,
  })
  await p.getByTitle('Приостановить проверку').click()
  await p.getByTitle('Продолжить проверку').waitFor()
  prev = await status(p)
  assert(prev.paused && prev.done > 0 && prev.done < count)
  assert.equal((await call(p, 'storageRead')).files.length, 0)
  await shot(p, 'scan')
  console.log('PASS folder picker, paused at', prev.done, 'of', prev.total)
}, opts)
await launch(async (p) => {
  await files(p)
  assert.deepEqual(await status(p), prev)
  await p.getByTitle('Продолжить проверку').click()
  // Close the app during an active scan. It must resume on the next launch without a second click.
  await p.waitForFunction((n) => document.querySelector('.scanCard progress')?.value > n, prev.done)
  mid = await status(p)
  assert(!mid.paused && mid.done > prev.done && mid.done < count)
  assert.equal(mid.id, prev.id)
  console.log('PASS retained pause, interrupt active task at', mid.done, 'of', count)
}, opts)
await launch(async (p, ctx, root, pid) => {
  const resumed = await status(p)
  assert.equal(resumed.id, mid.id)
  assert(!resumed.paused && resumed.done >= mid.done)
  await files(p)
  const added = await waitReview(p)
  assert.equal(added.matched, count)
  await button(p, /Добавить в медиатеку ·/).click()
  await p.locator('.scanCard').waitFor({ state: 'hidden', timeout: 30000 })
  initial = (await call(p, 'storageRead')).files
  assert.equal(initial.length, count)
  assert.equal(new Set(initial.map((x) => x.file)).size, count)
  await choose(p, pid, nested)
  const again = await waitReview(p)
  assert.equal(again.matched, 0)
  assert.equal(again.duplicates, count)
  await button(p, 'Готово').click()
  await p.locator('.scanCard').waitFor({ state: 'hidden' })
  await shot(p, 'files')
  console.log('PASS resumed, committed, nested repeat with zero duplicates')
}, opts)
const tracks = [initial[0], initial[1], initial[0]]
const list = { kind: 'list', title: 'Ночной маршрут', id: 'qa', tracks }
await launch(async (p) => {
  await call(p, 'storageWrite', {
    queue: tracks,
    position: 2,
    resume: { id: tracks[0].id, time: 0.25 },
    lists: [list],
  })
  await p.reload()
  await p.locator('main').waitFor()
  assert.deepEqual((await call(p, 'storageRead')).lists, [list])
}, opts)
assert(realpathSync(dir).startsWith(realpathSync(base) + sep))
assert(moved.startsWith(base + sep))
renameSync(dir, moved)
renameSync(join(moved, 'Ночь', 'Запись 01.wav'), join(moved, 'Ночь', 'Другой заголовок.wav'))
const canRead = (p, key) =>
  p.evaluate(async (k) => {
    const r = await fetch(await window.music.call('fileUrl', k), { headers: { Range: 'bytes=0-3' } })
    return r.status === 206 && (await r.text()) === 'RIFF'
  }, key)
async function preserved(p) {
  const state = await call(p, 'storageRead')
  assert.deepEqual(state.lists, [list])
  assert.deepEqual(state.queue, tracks)
  assert.equal(state.position, 2)
  assert.equal(state.resume.time, 0.25)
  assert.deepEqual(state.files, initial)
  assert(await canRead(p, tracks[0].file))
  assert.equal(await status(p), null)
}
await launch(async (p, ctx, root, pid) => {
  await files(p)
  assert.equal(await canRead(p, tracks[0].file), false)
  await choose(p, pid, moved, 'repair')
  const result = await waitReview(p)
  assert.equal(result.matched, count)
  assert(result.matches.every((m) => m.verified))
  assert(result.matches.some((m) => m.to === 'Другой заголовок.wav'))
  await shot(p, 'repair')
  await button(p, /Обновить пути ·/).click()
  await p.locator('.scanCard').waitFor({ state: 'hidden', timeout: 30000 })
  await preserved(p)
}, opts)
await launch(async (p) => {
  await preserved(p)
}, opts)
console.log('PASS native repair, rename, remounted bytes, queue A/B/A, position and playlist after restart')
