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
      await window.music.call('storageWrite', { files, settings: { originals: false, updates: false, searchSource: 'На устройстве' } })
      return performance.now() - start
    })
    const start = Date.now()
    await p.reload()
    await p.waitForSelector('main')
    const ready = Date.now() - start
    await p.getByText('Мои файлы', { exact: true }).first().click()
    const tracks = p.locator('main .track')
    await tracks.first().waitFor()
    const mounted = await tracks.count()
    assert(mounted > 0 && mounted < 100)
    assert.equal(await tracks.first().getAttribute('aria-setsize'), '100000')
    await p.locator('main').evaluate((main) => (main.scrollTop = main.scrollHeight))
    await p.locator('main [data-slot="99999"][data-track="local-99999"]').waitFor()
    assert((await tracks.count()) < 100)
    await p.locator('main').evaluate((main) => (main.scrollTop = 0))
    await p.locator('main [data-slot="0"][data-track="local-0"]').waitFor()
    const filter = p.locator('input.filter')
    const time = Date.now()
    await filter.fill('Трек 99999')
    await tracks.getByText('Трек 99999', { exact: true }).waitFor()
    assert.equal(await tracks.count(), 1)
    const filtered = Date.now() - time
    assert.equal(await p.evaluate(async () => (await window.music.call('storageRead')).files.length), 100000)
    const timings = await p.evaluate(async () => {
      const ms = []
      for (const text of ['Трек 99999','99999 трек']) {
        const start = performance.now()
        const hits = await window.music.call('searchLocal', {text})
        if (hits.length !== 1 || hits[0] !== 99999) throw Error('Index mismatch')
        ms.push(Math.round(performance.now()-start))
      }
      return ms
    })
    // Select the source through the live UI. A direct fixture write to settings can
    // race the player's initial sound-output preference on a brand new profile.
    await p.locator('aside').getByRole('radio', { name: 'Поиск', exact: true }).click()
    const source = p.getByRole('radio', { name: 'На устройстве', exact: true })
    await source.click()
    assert.equal(await source.getAttribute('aria-checked'), 'true')
    await p.waitForFunction(async () => (await window.music.call('storageRead')).settings?.searchSource === 'На устройстве')
    await p.locator('form.search input').fill('99999 трек')
    await p.locator('form.search input').press('Enter')
    await p.locator('main .searchOptions').waitFor()
    await tracks.getByText('Трек 99999', {exact:true}).waitFor()
    assert.equal(await tracks.count(),1)
    console.log('PASS 100000 synthetic files in WebView2 (ms)', { write, ready, filtered, mounted, coldIndex:timings[0], warmIndex:timings[1] })
  },
  { exe: process.env.TEST_EXE },
)
