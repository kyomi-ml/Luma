import assert from 'node:assert/strict'
import { mkdirSync } from 'node:fs'
import { launch } from './host-test.mjs'

const output = '.cache/qa070'
mkdirSync(output, { recursive: true })
const opts = { profile: 'backups-' + Date.now(), exe: process.env.TEST_EXE }
const a = { id: 'local-a', file: 'a', title: 'Ночная прогулка', artist: 'Луна', seconds: 120 }
const b = { ...a, id: 'local-b', file: 'b', title: 'До рассвета' }
const list = { kind: 'list', id: 'night', title: 'Вечерний плейлист', tracks: [b, a, b], shared: true }
const initial = {
  settings: { originals: false, updates: false, resume: true },
  queue: [a, b, a],
  position: 2,
  resume: { id: a.id, time: 80 },
  likes: [a],
  lists: [list],
  edits: { [a.id]: { title: 'Ночная прогулка · Концерт', artist: 'Луна' } },
}
const revised = {
  queue: [b],
  position: 0,
  resume: { id: b.id, time: 30 },
  likes: [b],
  lists: [],
  edits: { [a.id]: { title: 'После записи копии' } },
}
const call = (p, ...args) => p.evaluate((args) => window.music.call(...args), args)
const button = (root, name) => root.getByRole('button', { name, exact: true })
const ready = (p) => p.locator('.homeView').waitFor({ timeout: 30000 })
async function load(p, data) {
  await call(p, 'storageWrite', data)
  await p.reload()
  await ready(p)
}
async function open(p) {
  await p.locator('.bottom').getByText('Настройки', { exact: true }).click()
  await p.locator('.prefsNav').getByText('Хранилище', { exact: true }).click()
  await button(p, 'Резервные копии').click()
  const modal = p.getByRole('dialog', { name: 'Резервные копии', exact: true })
  await modal.waitFor()
  return modal
}
async function checkRestored(p) {
  const state = await call(p, 'storageRead')
  assert.deepEqual(state.queue, initial.queue)
  assert.equal(state.position, initial.position)
  assert.deepEqual(state.resume, initial.resume)
  assert.deepEqual(state.likes, initial.likes)
  assert.deepEqual(state.lists, [{ ...list, shared: false }])
  assert.deepEqual(state.edits, initial.edits)
}

let manual
await launch(async (p) => {
  await ready(p)
  assert.deepEqual(await call(p, 'backupList'), [])
  await load(p, initial)
  const create = await open(p)
  await button(create, 'Создать копию').click()
  await create.locator('.backupRow').waitFor()
  const copies = await call(p, 'backupList')
  assert.equal(copies.length, 1)
  manual = copies[0]
  assert.equal(manual.automatic, false)
  assert.equal(manual.damaged, false)
  assert.equal(manual.lists, 1)
  assert.equal(manual.queue, 3)
  assert.equal(manual.likes, 1)
  assert(manual.bytes > 0 && manual.createdAt > 0)
  await load(p, revised)
  const changed = await call(p, 'storageRead')
  assert.deepEqual(changed.edits, revised.edits)
  assert.deepEqual(changed.queue, revised.queue)
  assert.deepEqual(changed.lists, [])
  const restore = await open(p)
  await restore.locator('.backupRow').getByTitle('Восстановить копию').click()
  // The dialog runs the writer checkpoint and reloads the WebView after a successful transaction.
  await button(p, 'Восстановить').click()
  await ready(p)
  await checkRestored(p)
  const backups = await call(p, 'backupList')
  assert.equal(backups.length, 2)
  assert.equal(backups[1].id, manual.id)
  assert.equal(backups[0].automatic, true)
  assert.equal(backups[0].queue, 1)
  assert.equal(backups[0].lists, 0)
  assert.notEqual(backups[0].id, manual.id)
  const remove = await open(p)
  const rows = remove.locator('.backupRow')
  await rows.nth(1).waitFor()
  await p.mouse.move(640, 64)
  await p.waitForTimeout(500)
  await p.screenshot({ path: output + '/backups.png' })
  await rows.first().getByTitle('Удалить копию').click()
  await button(p, 'Удалить').click()
  await rows.nth(1).waitFor({ state: 'detached' })
  assert.deepEqual(await call(p, 'backupList'), [manual])
  await p.keyboard.press('Escape')
  console.log('PASS profile backup, metadata, closed list, A/B/A at 80s, automatic copy and deletion')
}, opts)

await launch(async (p) => {
  await ready(p)
  await checkRestored(p)
  assert.deepEqual(await call(p, 'backupList'), [manual])
  const dialog = await open(p)
  await dialog.locator('.backupRow').waitFor()
  assert.equal(await dialog.locator('.backupRow').count(), 1)
  await p.keyboard.press('Escape')
  console.log('PASS restored profile and saved backup after process restart')
}, opts)
