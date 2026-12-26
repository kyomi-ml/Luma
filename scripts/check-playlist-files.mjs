import { launch } from './host-test.mjs'
import { silentWave } from './fixture.mjs'
import { chooseFolder } from './choose-folder070.mjs'
import { mkdirSync, writeFileSync, readFileSync } from 'node:fs'
import { resolve, join } from 'node:path'
import { randomUUID } from 'node:crypto'
import assert from 'node:assert/strict'

const profile = 'playlist-' + randomUUID()
const root = resolve('.cache/v05/qa-' + profile)
const old = join(root, 'nosociety-music/profile/v5')
mkdirSync(old, { recursive: true })
const file = join(root, 'Тест.wav')
writeFileSync(file, silentWave(4))
writeFileSync(join(old, 'files.json'), JSON.stringify({ clip: file }))
const source = join(root, 'sample.m3u8')
const result = join(root, 'export.xspf')
writeFileSync(source, '#EXTM3U\nТест.wav\nhttps://example.invalid/track\nТест.wav\n')
await launch(
  async (p, ctx, dir, pid) => {
    await p.evaluate(async () => {
      await window.music.call('importSelected', { groups: [], files: true })
      await window.music.call('storageWrite', {
        files: [{ id: 'local-clip', title: 'Тест', file: 'clip', seconds: 4 }],
        settings: { originals: false, updates: false },
      })
    })
    await p.reload()
    const button = (name) => p.getByRole('button', { name, exact: true })
    await p.locator('aside').getByRole('radio', { name: 'Плейлисты', exact: true }).click()
    await Promise.all([chooseFolder(pid, source, true), button('Импорт плейлиста').click()])
    await p.getByText('sample', { exact: true }).first().waitFor()
    await button('Экспорт плейлиста').click()
    await p.getByRole('combobox', { name: 'Формат', exact: true }).selectOption('xspf')
    await Promise.all([chooseFolder(pid, result, true), button('Сохранить как…').click()])
    await p.locator('dialog').waitFor({ state: 'hidden', timeout: 15000 }).catch(async error => {
      const problem = await p.locator('dialog [role="alert"]').first().textContent({timeout:2000}).catch(()=>null)
      throw problem ? new Error(problem) : error
    })
    const xml = readFileSync(result, 'utf8')
    assert.equal(xml.match(/<location>/g)?.length, 2)
    assert(!xml.includes('example.invalid'))
    await p.reload()
    await p.waitForSelector('main')
    const rows = await p.evaluate(async () => (await window.music.call('storageRead')).lists[0].tracks)
    assert.deepEqual(
      rows.map((t) => t.file),
      ['clip', 'clip'],
    )
    console.log(
      'PASS native M3U8 picker, ignored remote URL, saved duplicates, native XSPF export and restart',
    )
  },
  { profile, exe: process.env.TEST_EXE },
)
