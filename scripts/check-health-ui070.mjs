import { launch, waitForHost } from './host-test.mjs'
import assert from 'node:assert/strict'
import { mkdirSync } from 'node:fs'

const output = '.cache/qa070'
mkdirSync(output, { recursive: true })
const opts = { profile: 'health-' + Date.now(), exe: process.env.TEST_EXE }
const a = {
  id: 'local-qa1',
  file: 'qa1',
  title: 'Отражение',
  artist: 'Луна',
  album: 'Вечер',
  cover:
    'data:image/svg+xml,' +
    encodeURIComponent(
      '<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48"><circle cx="24" cy="24" r="20" fill="#ccc"/></svg>',
    ),
  format: 'FLAC · Lossless',
  seconds: 180,
}
const b = {
  id: 'local-qa2',
  file: 'qa2',
  title: 'Запись 02',
  titleFromFile: true,
  artist: 'Локальный файл',
  album: '',
  format: 'WAV',
  seconds: 115,
}
const c = {
  ...a,
  id: 'local-qa3',
  file: 'qa3',
  title: 'Отражение!',
  album: 'Другая запись',
  seconds: 235,
  cover: '',
}
const expected = { category: 'all', query: 'Луна', duration: 3 }
const namedRule = { name: 'Луна до трёх минут', rule: expected }
const read = (p) => p.evaluate(() => window.music.call('storageRead'))
const button = (where, name) => where.getByRole('button', { name, exact: true })
async function open(p) {
  await p.locator('aside').getByRole('radio', { name: 'Мои файлы', exact: true }).click()
  await button(p, 'Проверка медиатеки').first().click()
  await p.locator('.fileHealth').waitFor()
}
async function results(p, ...items) {
  const expected = items.map((t) => t.id)
  await p.waitForFunction((ids) => {
    const view = document.querySelector('.healthRows[aria-busy=false]')
    const rows = view && Array.from(view.querySelectorAll('[data-health-id]'), (r) => r.dataset.healthId)
    return rows?.length === ids.length && rows.every((id, i) => id === ids[i])
  }, expected)
}
const choose = (p, label) => p.locator('.healthTabs').getByRole('radio', { name: label, exact: true }).click()
async function shot(p, file) {
  await p.mouse.move(10, 10)
  await p.waitForTimeout(500)
  const overflow = await p.evaluate(() =>
    Array.from(
      document.querySelectorAll('dialog[open],.fileHealth,.healthBar,.healthRows,.healthRow,.healthEditor'),
    )
      .filter((el) => el.scrollWidth > el.clientWidth + 3)
      .map((el) => el.className),
  )
  await p.screenshot({ path: output + '/' + file + '.png' })
  assert.deepEqual(overflow, [], file)
}
await launch(async (p) => {
  await p.locator('.homeView').waitFor()
  await p.evaluate(
    (files) => window.music.call('storageWrite', { files, settings: { originals: false, updates: false } }),
    [a, b, c],
  )
  await p.reload()
  await p.locator('.homeView').waitFor()
  await open(p)
  await results(p, a, b, c)
  await shot(p, 'health')
  await choose(p, 'Похожие')
  await results(p, a, c)
  await choose(p, 'Без обложки')
  await results(p, b, c)
  await choose(p, 'Неполные теги')
  await results(p, b)
  await choose(p, 'Все файлы')
  await p.getByLabel('Длительность файла').selectOption('3')
  await p.getByLabel('Поиск по файлам').fill('Луна')
  await results(p, a)
  await p.getByTitle('Сохранить подборку', { exact: true }).click()
  const form = p.locator('.healthSave')
  assert(await form.locator('button[type=submit]').isDisabled())
  await form.getByLabel('Название подборки').fill(namedRule.name)
  await form.locator('button[type=submit]').click()
  await waitForHost(p, async () => (await window.music.call('storageRead')).fileRules?.length === 1)
  await p.getByLabel('Мои подборки', { exact: true }).selectOption('')
  await results(p, a, b, c)
  await p.getByTitle('Сохранить подборку', { exact: true }).click()
  await form.getByLabel('Название подборки').fill(' ' + namedRule.name.toUpperCase() + ' ')
  await form.getByText('Это название уже занято').waitFor()
  assert(await form.locator('button[type=submit]').isDisabled())
  await button(form, 'Отмена').click()

  await p.locator('[data-health-id="local-qa2"] .icon').click()
  const editor = p.locator('.healthEditor')
  await editor.getByLabel('Название').fill('  ')
  assert(await editor.locator('button[type=submit]').isDisabled())
  await editor.getByLabel('Название').fill('Север')
  await editor.getByLabel('Исполнитель').fill('Луна')
  await editor.getByLabel('Альбом').fill('Ночь')
  await editor.locator('button[type=submit]').click()
  await waitForHost(p, async () => (await window.music.call('storageRead')).files[1]?.title === 'Север')
  await p.getByLabel('Мои подборки', { exact: true }).selectOption(namedRule.name)
  await results(p, a, b)
  await p.getByTitle('Удалить подборку', { exact: true }).click()
  await button(form, 'Отмена').click()
  await p.keyboard.press('Escape')
  console.log(
    'PASS library checks, invalid actions, metadata edit, saved automatic selection and cancellation',
  )
}, opts)

await launch(async (p) => {
  await p.locator('.homeView').waitFor()
  const stored = await read(p)
  assert.deepEqual(stored.fileRules, [namedRule])
  assert.deepEqual(
    stored.files.map((t) => t.file),
    [a.file, b.file, c.file],
  )
  const edited = stored.files[1]
  assert.equal(edited.title, 'Север')
  assert.equal(edited.artist, 'Луна')
  assert.equal(edited.album, 'Ночь')
  assert(!edited.titleFromFile)
  await open(p)
  await p.getByLabel('Мои подборки', { exact: true }).selectOption(namedRule.name)
  await results(p, a, b)
  const session = await p.context().newCDPSession(p)
  await session.send('Emulation.setDeviceMetricsOverride', {
    width: 390,
    height: 844,
    deviceScaleFactor: 1,
    mobile: false,
  })
  await p.locator('select.healthMobile').waitFor()
  await shot(p, 'health-390')
  await p.locator('select.healthMobile').selectOption('tags')
  await results(p)
  await p.locator('select.healthMobile').selectOption('all')
  await results(p, a, b)
  await session.send('Emulation.clearDeviceMetricsOverride')
  console.log(
    'PASS saved file rules, edited tags, retained file references and 390px library layout after restart',
  )
}, opts)
