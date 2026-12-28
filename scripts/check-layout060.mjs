import { launch } from './host-test.mjs'
import assert from 'node:assert/strict'
import { mkdirSync } from 'node:fs'

const output = '.cache/qa060'
mkdirSync(output, { recursive: true })
await launch(
  async (p) => {
    const session = await p.context().newCDPSession(p)
    const resize = async (width, height) => {
      await session.send('Emulation.setDeviceMetricsOverride', {
        width,
        height,
        deviceScaleFactor: 1,
        mobile: false,
      })
      await p.waitForTimeout(360)
    }
    async function check(name) {
      await p.waitForTimeout(410)
      const bad = await p.evaluate(() =>
        [
          ...document.querySelectorAll(
            'main,footer,.bar,.touchNav,.inspectorScroll,.shell,.homeHead,.layoutItem,.libraryShortcuts',
          ),
        ]
          .filter((n) => n.scrollWidth > n.clientWidth + 3)
          .map((n) => n.tagName + '.' + n.className),
      )
      await p.screenshot({ path: output + '/' + name + '.png' })
      assert.deepEqual(bad, [], name)
    }
    const touch = async (name) => p.locator('.touchNav').getByText(name, { exact: true }).click()
    const icon = (title) => p.getByTitle(title, { exact: true }).first().click()
    await p.waitForSelector('.homeView')
    await p.waitForTimeout(2000)
    for (const [w, h] of [
      [320, 680],
      [390, 844],
      [430, 932],
    ]) {
      await resize(w, h)
      await p.locator('.touchNav').waitFor()
      await check('phone-' + w)
    }
    await resize(390, 844)
    await p.locator('.customButton').click()
    await check('phone-custom')
    await icon('Закрыть панель')
    await touch('Медиатека')
    await check('phone-library')
    await touch('Поиск')
    await p.locator('.search input').fill('Тест')
    await p.locator('.search input').press('Enter')
    await p.locator('main .searchOptions').getByRole('radio', { name: 'Треки', exact: true }).waitFor()
    assert.equal(await p.getByRole('radio', { name: 'На устройстве', exact: true }).count(), 0)
    await check('phone-search')
    await touch('Настройки')
    await p.locator('.prefsNav input').fill('прозрачность')
    await p.locator('.prefsNav input').press('Enter')
    await p.getByLabel('Снизить прозрачность').check()
    await p.waitForSelector('.shell[data-solid]')
    await check('phone-settings')
    await p.getByLabel('Снизить прозрачность').uncheck()
    await touch('Главная')
    await resize(870, 600)
    await icon('Очередь')
    await check('narrow-queue')
    await icon('Закрыть панель')
    await resize(1330, 875)
    await icon('Статистика')
    await p.waitForFunction(
      () => document.querySelector('.listeningSummary>div:last-child strong')?.innerText === '0 с',
    )
    await check('stats')
    await icon('Назад')
    await session.send('Emulation.setEmulatedMedia', {
      features: [{ name: 'prefers-reduced-motion', value: 'reduce' }],
    })
    await p.waitForSelector('.shell[data-still]')
    await check('still')
    await session.send('Emulation.clearDeviceMetricsOverride')
    console.log('PASS responsive WebView at 320, 390, 430, overlay 870, stats and reduced motion 1330')
  },
  { exe: process.env.TEST_EXE },
)
