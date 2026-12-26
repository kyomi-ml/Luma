import { launch } from './host-test.mjs'
import assert from 'node:assert/strict'

await launch(
  async (p) => {
    p.setDefaultTimeout(60000)
    const write = await p.evaluate(async () => {
      const files = Array.from({ length: 100000 }, (_, i) => ({
        id: 'local-' + i,
        file: 'file-' + i,
        title: 'Трек ' + i,
        artist: 'Тест',
        seconds: 120,
      }))
      const start = performance.now()
      await window.music.call('storageWrite', { files, settings: { originals: false, updates: false } })
      return performance.now() - start
    })
    const start = Date.now()
    await p.reload()
    await p.waitForSelector('main')
    const ready = Date.now() - start
    await p.getByText('Мои файлы', { exact: true }).first().click()
    const tracks = p.locator('main .track')
    await tracks.first().waitFor()
    assert.equal(await tracks.count(), 100)
    const filter = p.locator('input.filter')
    const time = Date.now()
    await filter.fill('Трек 99999')
    await tracks.getByText('Трек 99999', { exact: true }).waitFor()
    assert.equal(await tracks.count(), 1)
    const filtered = Date.now() - time
    assert.equal(await p.evaluate(async () => (await window.music.call('storageRead')).files.length), 100000)
    console.log('PASS 100000 synthetic files in WebView2 (ms)', { write, ready, filtered })
  },
  { exe: process.env.TEST_EXE },
)
