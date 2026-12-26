import { launch } from './host-test.mjs'
import { taggedSample } from './catalog-fixture.mjs'
import { mkdirSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { randomUUID } from 'node:crypto'
import assert from 'node:assert/strict'

const profile = 'reindex-' + randomUUID()
const root = resolve('.cache/v05/qa-' + profile, 'nosociety-music/profile/v5')
mkdirSync(root, { recursive: true })
const clip = join(root, 'sample.mp3')
writeFileSync(clip, taggedSample)
writeFileSync(join(root, 'files.json'), JSON.stringify({ clip }))
const files = [
  { id: 'local-clip', file: 'clip', title: 'Edited title', artist: '', album: 'Edited album', year: 2005 },
  { id: 'local-gone', file: 'gone', title: 'Missing' },
]
await launch(async (p) => {
  const button = (name) => p.getByRole('button', { name, exact: true })
  const read = () => p.evaluate(async () => (await window.music.call('storageRead')).files)
  await p.evaluate((files) => window.music.call('storageWrite', {
    files, settings: { originals: false, updates: false, sounds: false },
  }), files)
  await p.reload()
  await p.locator('.homeView').waitFor()
  if (await button('Решить позже').isVisible()) await button('Решить позже').click()
  await p.locator('aside').getByRole('radio', { name: 'Мои файлы', exact: true }).click()
  const check = async () => {
    await button('Обновить теги альбомов').click()
    await button('Проверить').click()
    await p.getByText('Записей к обновлению · 1', { exact: true }).waitFor()
    await p.getByText(/Не удалось прочитать · 1/).waitFor()
  }
  await check()
  await p.keyboard.press('Escape')
  assert.deepEqual(await read(), files)
  await check()
  await button('Применить').click()
  await p.locator('dialog').waitFor({ state: 'detached' })
  await p.reload()
  await p.locator('.homeView').waitFor()
  assert.deepEqual(await read(), [
    { ...files[0], albumArtist: 'Host', compilation: true, trackNumber: 7, discNumber: 2 },
    files[1],
  ])
  console.log('PASS mounted ID3 tags, unchanged preview, unavailable file, confirmation and restart')
}, { profile, exe: process.env.TEST_EXE })
