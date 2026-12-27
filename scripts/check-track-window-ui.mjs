import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { mkdirSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { silentWave } from './fixture.mjs'
import { launch, waitForHost } from './host-test.mjs'

const profile = 'window-' + randomUUID()
const root = resolve('.cache/v05/qa-' + profile, 'nosociety-music/profile/v5')
mkdirSync(root, { recursive: true })
const wave = join(root, 'test.wav')
writeFileSync(wave, silentWave(45))
writeFileSync(join(root, 'files.json'), JSON.stringify({ clip: wave }))
const count = 2400
await launch(
  async (p) => {
    p.setDefaultTimeout(15000)
    await p.addInitScript(() => {
      let bridge
      window.remoteLookups = []
      Object.defineProperty(window, 'music', {
        get: () => bridge,
        set(api) {
          bridge = {
            ...api,
            async call(op, ...args) {
              if (op === 'chart') return []
              if (['album', 'artist', 'search'].includes(op)) {
                window.remoteLookups.push(op)
                throw Error('Unexpected online request')
              }
              return api.call(op, ...args)
            },
          }
        },
      })
    })
    await p.evaluate(async (count) => {
      const files = Array.from({ length: count }, (_, i) => ({
        id: 'local-' + i,
        file: 'clip',
        title: 'Sample ' + String(i).padStart(4, '0'),
        artist: 'Window Artist',
        album: 'Release ' + Math.floor(i / 20),
        discNumber: i % 20 < 10 ? 2 : 1,
        trackNumber: (i % 10) + 1,
        seconds: 45,
      }))
      await window.music.call('storageWrite', {
        files,
        settings: {
          originals: false, updates: false, autoplay: false, sounds: false, searchSource: 'На устройстве',
        },
      })
    }, count)
    await p.reload()
    await p.locator('.homeView').waitFor()
    const later = p.getByRole('button', { name: 'Решить позже', exact: true })
    if (await later.isVisible()) await later.click()
    const nav = (name) => p.locator('aside').getByRole('radio', { name, exact: true }).click()
    const back = () => p.getByTitle('Назад', { exact: true }).first().click()
    const main = p.locator('main')
    const track = (slot) => main.locator('[data-slot="' + slot + '"]')
    const checkFocus = (slot) => p.waitForFunction(
      (n) => document.activeElement?.closest('[data-slot]')?.dataset.slot === String(n), slot,
    )
    await nav('Мои файлы')
    await track(0).waitFor()
    assert.equal(await track(0).getAttribute('aria-setsize'), String(count))
    assert.equal(await main.getByText('Показать ещё', { exact: true }).count(), 0)
    await track(0).locator('.artButton').focus()
    await p.keyboard.press('End')
    await checkFocus(count - 1)
    await p.keyboard.press('ArrowUp')
    await checkFocus(count - 2)
    await p.keyboard.press('Shift+Tab')
    await checkFocus(count - 3)
    await p.keyboard.press('Tab')
    await checkFocus(count - 2)
    await p.keyboard.press('Home')
    await checkFocus(0)
    await p.keyboard.press('PageDown')
    await p.waitForFunction(() => Number(document.activeElement.closest('[data-slot]')?.dataset.slot) > 0)
    const stats = await main.evaluate(async (root) => {
      const samples = []
      let maxRows = 0
      let last = await new Promise(requestAnimationFrame)
      for (let frame = 1; frame <= 90; frame++) {
        root.scrollTop += frame < 60 ? 90 : -70
        const now = await new Promise(requestAnimationFrame)
        samples.push(now - last)
        last = now
        maxRows = Math.max(maxRows, root.querySelectorAll('[data-slot]').length)
      }
      samples.sort((a, b) => a - b)
      return { maxRows, frameMedian: samples[45], frameP95: samples[85], max: samples.at(-1) }
    })
    assert(stats.maxRows > 0 && stats.maxRows < 100)
    console.log('PASS bounded DOM, keyboard and scroll frames in ms', stats)
    const deep = 1745
    await main.evaluate((root, n) => {
      const list = root.querySelector('.trackRows')
      const pitch = list.querySelector('.track').getBoundingClientRect().height
      root.scrollTop += list.getBoundingClientRect().top - root.getBoundingClientRect().top + (n - 2) * pitch
    }, deep)
    await track(deep).waitFor()
    assert.equal(await track(deep).getAttribute('data-track'), 'local-' + deep)
    const top = await main.evaluate((root) => root.scrollTop)
    await track(deep).getByText('Window Artist', { exact: true }).click()
    await main.getByRole('heading', { name: 'Window Artist', exact: true }).waitFor()
    await back()
    await checkFocus(deep)
    assert(Math.abs((await main.evaluate((root) => root.scrollTop)) - top) < 3)
    await track(deep).getByTitle('Ещё', { exact: true }).click()
    await p.getByRole('button', { name: 'К альбому', exact: true }).click()
    await main.getByRole('heading', { name: 'Release 87', exact: true }).waitFor()
    assert.equal(await main.locator('.track').first().getAttribute('data-track'), 'local-1750')
    await back()
    await checkFocus(deep)
    await track(deep).locator('.artButton').click()
    await p.locator('.mainPlay[aria-label="Пауза"]').waitFor()
    await waitForHost(p, async (n) => {
      const s = await window.music.call('storageRead')
      return s.position === n && s.queue?.[n]?.id === 'local-' + n && s.queue.length === s.files.length
    }, deep)
    await p.locator('.mainPlay[aria-label="Пауза"]').click()
    const filter = main.getByPlaceholder('Фильтр')
    await filter.fill('Sample 17')
    await track(0).waitFor()
    await track(0).locator('.artButton').focus()
    await p.keyboard.press('End')
    await checkFocus(99)
    await p.keyboard.press('Enter')
    await waitForHost(p, async () => {
      const s = await window.music.call('storageRead')
      return s.position === 99 && s.queue?.[99]?.id === 'local-1799' && s.queue.length === 100
    })
    await p.locator('.mainPlay[aria-label="Пауза"]').click()
    await nav('Плейлисты')
    await back()
    await checkFocus(99)
    assert.equal(await filter.inputValue(), 'Sample 17')
    // Select the source through the live UI. A direct fixture write to settings can
    // race the player's initial sound-output preference on a brand new profile.
    await p.locator('aside').getByRole('radio', { name: 'Поиск', exact: true }).click()
    const source = p.getByRole('radio', { name: 'На устройстве', exact: true })
    await source.click()
    assert.equal(await source.getAttribute('aria-checked'), 'true')
    await waitForHost(p, async () => (await window.music.call('storageRead')).settings?.searchSource === 'На устройстве')
    const search = p.getByPlaceholder('Поиск музыки')
    await search.fill('Sample')
    await search.press('Enter')
    await main.locator('.searchOptions').waitFor()
    await track(0).waitFor()
    await search.press('ArrowDown')
    await checkFocus(0)
    assert.deepEqual(await p.evaluate(() => window.remoteLookups), [])
    console.log('PASS local album and artist, back, focus, active slot, full and filtered queues and search')
  },
  { profile, exe: process.env.TEST_EXE },
)
