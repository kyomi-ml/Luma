import { launch } from './host-test.mjs'
import assert from 'node:assert/strict'

// Sample the actual WebView during pointer reversals, a drag and the second after release.
await launch(
  async (p) => {
    await p.locator('.customButton').click()
    const items = p.locator('.layoutItem')
    const wave = items.filter({ hasText: 'Моя волна' })
    const start = await wave.boundingBox()
    const end = await items.first().boundingBox()
    await p.waitForTimeout(500)
    await p.evaluate(() => {
      const sample = (window.frameSample = { times: [], running: true, input: [] })
      document.addEventListener('pointermove', (e) => sample.input.push(performance.now() - e.timeStamp))
      requestAnimationFrame(function tick(t) {
        sample.times.push(t)
        if (sample.running && sample.times.length < 2500) requestAnimationFrame(tick)
      })
    })
    for (let i = 0; i < 4; i++) {
      await p.mouse.move(900, 280, { steps: 20 })
      await p.mouse.move(75, 180, { steps: 20 })
    }
    await p.mouse.move(start.x + 14, start.y + 15)
    await p.mouse.down()
    await p.mouse.move(end.x + 14, end.y + 16, { steps: 10 })
    await p.mouse.move(end.x + 16, end.y + 15)
    await p.mouse.up()
    await p.waitForTimeout(1150)
    assert((await items.first().innerText()).includes('Моя волна'))
    console.log(
      'PASS drag',
      await p.evaluate(() => {
        const sample = window.frameSample
        sample.running = false
        const describe = (a) => {
          a.sort((x, y) => x - y)
          return [
            a.length,
            ...[0.5, 0.95, 1].map((n) => Number(a[Math.floor((a.length - 1) * n)]?.toFixed(2))),
          ]
        }
        const dt = sample.times.slice(1).map((v, i) => v - sample.times[i])
        return { size: [innerWidth, innerHeight], frameMs: describe(dt), inputMs: describe(sample.input) }
      }),
    )
    await p.getByTitle('Сбросить раскладку').click()
    assert((await items.first().innerText()).includes('Продолжить'))
    await p.locator('.customize').getByText('Отмена').click()
    await p.locator('.inspector').waitFor({ state: 'hidden' })
    if (await p.locator('.block-albums img').count()) {
      const session = await p.context().newCDPSession(p)
      await session.send('Emulation.setDeviceMetricsOverride', {
        width: 390,
        height: 844,
        deviceScaleFactor: 1,
        mobile: false,
      })
      await p.mouse.move(42, 52)
      await p.waitForTimeout(1000)
      await p.screenshot({ path: '.cache/qa060/compact-home.png' })
      await session.send('Emulation.clearDeviceMetricsOverride')
    }
  },
  { exe: process.env.TEST_EXE },
)
