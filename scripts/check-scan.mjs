import { launch } from './host-test.mjs'
import assert from 'node:assert/strict'
await launch(
  async (p) => {
    await p.addInitScript(() => {
      let api
      Object.defineProperty(window, 'music', {
        get: () => api,
        set: (v) => {
          const call = v.call
          const rows = Array.from({ length: 15 }, (_, i) => ({
            id: String(i + 1),
            title: 'Запись ' + i,
            artist: 'Тест',
          }))
          api = {
            ...v,
            call: async (name, ...args) => {
              if (name === 'profileOpen')
                return { ...(await call(name, ...args)), account: { name: 'Тест', uid: '0' } }
              if (name === 'account') return { name: 'Тест', uid: '0' }
              if (name === 'avatar') return ''
              if (name === 'playlists') return { items: [] }
              if (name === 'favorites') return rows
              if (name === 'scanQuality') {
                await new Promise((r) => setTimeout(r, 40))
                return 'FLAC · Lossless'
              }
              return call(name, ...args)
            },
          }
        },
      })
    })
    await p.reload()
    await p.getByTitle('Качество и дубли', { exact: true }).click()
    await p.waitForSelector('.analysisRow')
    const button = p.locator('.presets button').first()
    await button.click()
    await p.waitForTimeout(750)
    assert.equal(await button.isEnabled(), true)
    const before = await button.boundingBox()
    await button.evaluate((b) => {
      window.scanButton = b
      window.counter = 0
      new MutationObserver((s) => (window.counter += s.filter((x) => x.type === 'childList').length)).observe(
        b,
        { subtree: true, childList: true },
      )
    })
    await p.waitForTimeout(1600)
    const after = await button.boundingBox()
    assert.equal(before.width, after.width)
    assert(await button.evaluate((b) => b === window.scanButton && window.counter === 0))
    console.log('PASS stable scan across', await p.locator('.scanMeter output').innerText(), 'rows')
    await button.click()
    await p.waitForSelector('.scanMeter progress', { state: 'detached' })
    await button.click()
    await p.getByText('Без потерь · 15', { exact: true }).waitFor()
    await p.waitForSelector('.scanMeter progress', { state: 'detached' })
    console.log('PASS stop and rescan')
    await p.getByText('Настройки', { exact: true }).first().click()
    await p.locator('.prefsNav').getByText('Воспроизведение', { exact: true }).click()
    const session = await p.context().newCDPSession(p)
    await session.send('Emulation.setDeviceMetricsOverride', {
      width: 870,
      height: 600,
      deviceScaleFactor: 1,
      mobile: false,
    })
    assert.equal(await p.evaluate(() => innerWidth), 870)
    await p.waitForTimeout(500)
    await p.screenshot({ path: '.cache/v05/compact.png' })
    console.log(
      'layout',
      await p.evaluate(() => [
        innerWidth,
        innerHeight,
        ...[...document.querySelectorAll('main,footer,.prefsNav,.prefBody,.bar')]
          .filter((e) => e.scrollWidth - e.clientWidth > 3)
          .map((e) => e.className),
      ]),
    )
  },
  { exe: process.env.TEST_EXE },
)
