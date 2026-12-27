import { launch, waitForHost } from './host-test.mjs'
import assert from 'node:assert/strict'
import { mkdirSync } from 'node:fs'

const output = '.cache/qa060'
mkdirSync(output, { recursive: true })
const opts = { profile: 'personal-' + Date.now(), exe: process.env.TEST_EXE }
const a = { id: 'local-a', file: 'a', title: 'Тестовая запись', artist: 'Профиль A', seconds: 120 }
const b = { ...a, id: 'local-b', file: 'b', title: 'Вторая запись' }
const list = { kind: 'list', title: 'Вечерний плейлист', id: 'local-list', tracks: [b, a, b] }
const read = (p) => p.evaluate(() => window.music.call('storageRead'))
const button = (p, name) => p.getByRole('button', { name, exact: true })
const nav = (p, name) => p.locator('aside').getByRole('radio', { name, exact: true })
async function switchTo(p, name) {
  await button(p, 'Сменить профиль').click()
  const option = p.locator('.people>button').filter({ hasText: name })
  if (await option.count()) await option.click()
  else {
    await p.getByLabel('Название профиля').fill(name)
    await button(p, 'Создать').click()
  }
  await p
    .locator('.profile strong')
    .getByText(name, { exact: true })
    .or(p.locator('.profile strong').filter({ hasText: name }))
    .first()
    .waitFor()
}
const shot = async (p, name) => {
  await p.mouse.move(650, 65)
  await p.waitForTimeout(475)
  await p.screenshot({ path: output + '/' + name + '.png' })
}
await launch(async (p) => {
  await p.locator('.homeView').waitFor()
  await button(p, 'Настроить главную').click()
  await shot(p, 'customize')
  await button(p, 'Скрыть · Моя волна').click()
  assert.equal(await p.locator('.hero').count(), 0)
  await button(p, 'Отмена').click()
  await p.locator('.hero').waitFor()
  await button(p, 'Настроить главную').click()
  await button(p, 'Выше · Моя волна').click()
  await button(p, 'Скрыть · На повторе').click()
  await p.getByLabel('Стартовый раздел').selectOption('library')
  await button(p, 'Готово').first().click()
  await p.waitForFunction(
    async () => (await window.music.call('storageRead')).homeLayout?.start === 'library',
  )
  assert.deepEqual((await read(p)).homeLayout.hidden, ['repeat'])
  assert.equal((await read(p)).homeLayout.order[0], 'wave')
  await p.evaluate((s) => window.music.call('storageWrite', s), {
    settings: { originals: false, updates: false },
    lists: [list],
    queue: [a, b, a],
    position: 2,
    resume: { id: a.id, time: 80 },
    files: [a, b],
  })
  await p.reload()
  await p.locator('.libraryShortcuts').waitFor()
  console.log('PASS home live preview, cancel, reorder, visibility and start page')
}, opts)

await launch(async (p) => {
  await p.locator('.libraryShortcuts').waitFor()
  await shot(p, 'library')
  await button(p, 'Очередь').click()
  await p.locator('.qRow.selected').waitFor()
  assert.equal(await p.locator('.qRow').count(), 3)
  await shot(p, 'queue')
  await button(p, 'Убрать из очереди').first().click()
  await p.locator('.queueTools').getByText('Вернуть').click()
  assert.equal(await p.locator('.qRow').count(), 3)
  await button(p, 'О треке').click()
  await p.locator('.trackInfo').waitFor()
  await shot(p, 'info')
  await button(p, 'Закрыть панель').click()
  await p.locator('nav.saved button').first().click()
  await button(p, 'Доступ к плейлисту').click()
  await button(p, 'Открыть доступ').click()
  await waitForHost(p, async () => (await window.music.call('storageRead')).lists[0].shared)
  await button(p, 'Сменить профиль').click()
  await shot(p, 'profiles')
  await p.keyboard.press('Escape')
  await switchTo(p, 'Луна')
  const local = await read(p)
  assert.equal(local.homeLayout, undefined)
  assert.deepEqual(local.queue, [])
  assert.deepEqual(local.lists, [])
  assert.equal(local.files.length, 2)
  await nav(p, 'Медиатека').click()
  await p.locator('.publicLists button').click()
  assert.equal(await button(p, 'Изменить плейлист').count(), 0)
  assert.equal(await button(p, 'Удалить плейлист').count(), 0)
  assert.equal(await p.locator('.track').count(), 3)
  await button(p, 'Сохранить копию').click()
  await button(p, 'Изменить плейлист').waitFor()
  await waitForHost(p, async () => (await window.music.call('storageRead')).lists.length === 1)
  const copied = (await read(p)).lists[0]
  assert.notEqual(copied.id, list.id)
  assert.deepEqual(copied.tracks, list.tracks)
  assert(!copied.shared)
  await switchTo(p, 'Гость')
  const original = await read(p)
  assert.deepEqual(original.resume, { id: a.id, time: 80 })
  assert.equal(original.position, 2)
  await p.locator('nav.saved button').first().click()
  await button(p, 'Доступ к плейлисту').click()
  await button(p, 'Закрыть доступ').click()
  await switchTo(p, 'Луна')
  await nav(p, 'Медиатека').click()
  assert.equal(await p.locator('.publicLists').count(), 0)
  assert.equal((await read(p)).lists[0].id, copied.id)
  await p.getByText('Настройки', { exact: true }).first().click()
  await p.locator('.prefsNav').getByText('Интерфейс', { exact: true }).click()
  await shot(p, 'settings')
  console.log('PASS restart, queue undo A/B/A at 80s, share, local switch, private copy and revocation')
}, opts)
