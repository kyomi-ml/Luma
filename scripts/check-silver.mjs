import { launch } from './host-test.mjs'
import { mkdirSync } from 'node:fs'
import assert from 'node:assert/strict'

const root = '.cache/qa060'
mkdirSync(root, { recursive: true })
await launch(
  async (p) => {
    async function check(name, selector) {
      const target = p.locator(selector).first()
      await p.mouse.move(640, 64)
      await p.waitForTimeout(500)
      const image = await target.screenshot({ path: root + '/silver-' + name + '.png' })
      // Check composited pixels including glass reflections and the canvas shader.
      const metrics = await p.evaluate(async (bytes) => {
        const img = new Image()
        img.src = 'data:image/png;base64,' + bytes
        await img.decode()
        const c = document.createElement('canvas')
        c.width = img.width
        c.height = img.height
        const g = c.getContext('2d')
        g.drawImage(img, 0, 0)
        const data = g.getImageData(0, 0, c.width, c.height).data
        let max = 0,
          chromatic = 0,
          blue = 0
        for (let i = 0; i < data.length; i += 4) {
          const r = data[i],
            green = data[i + 1],
            b = data[i + 2]
          const diff = Math.max(r, b, green) - Math.min(r, b, green)
          max = Math.max(diff, max)
          if (diff > 4) chromatic++
          if (b - Math.max(r, green) > 4) blue++
        }
        return { pixels: c.width * c.height, chromatic, blue, max }
      }, image.toString('base64'))
      console.log(name, metrics)
      return metrics
    }
    await p.waitForSelector('.nocturne')
    const results = [await check('wave', '.nocturne'), await check('rail', 'aside.panel')]
    await p.locator('.customButton').click()
    results.push(await check('layout', '.inspector'))
    await p.getByTitle('Закрыть панель').click()
    await p.locator('.bottom').getByText('Настройки').click()
    await p.locator('.prefsNav').getByText('Интерфейс', { exact: true }).click()
    await p.locator('.prefBody').waitFor()
    results.push(await check('settings', '.prefBody'), await check('prefs', '.prefsNav'))
    const switches = p.locator('.prefBody input[type=checkbox]')
    assert((await switches.count()) >= 5)
    await p.getByLabel('Снизить прозрачность').check()
    results.push(await check('solid', '.prefBody'))
    assert(results.every((m) => m.chromatic === 0))
    console.log('PASS silver UI, no tinted pixels beyond 4/255')
  },
  { exe: process.env.TEST_EXE },
)
