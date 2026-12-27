import { launch, waitForHost } from './host-test.mjs'
import assert from 'node:assert/strict'
import { mkdirSync } from 'node:fs'

const output = '.cache/qa060'
mkdirSync(output, { recursive: true })
await launch(
  async (p) => {
    const bar = p.locator('.bar .windowBtns')
    await bar.waitFor()
    await p.waitForTimeout(2000)
    await p.locator('.toast').waitFor({ state: 'hidden', timeout: 8500 })
    await p.mouse.move(640, 66)
    const metrics = await bar.locator('button').evaluateAll((bs) =>
      bs.map((b) => {
        const { x, y, width, height } = b.getBoundingClientRect()
        const dot = getComputedStyle(b, '::before')
        return [b.title, x + width / 2, y + height / 2, dot.width, dot.height, dot.backgroundColor]
      }),
    )
    console.log('controls', metrics)
    assert.deepEqual(
      metrics.map((x) => x[0]),
      ['Закрыть', 'Свернуть', 'Во весь экран'],
    )
    assert(metrics.every((x) => x[3] === '12px' && x[4] === '12px' && x[2] === metrics[0][2]))
    assert.equal(metrics[2][1] - metrics[0][1], 40)
    await p.screenshot({ path: output + '/main.png' })
    await bar.locator('.expand').hover()
    await p.waitForFunction(() => getComputedStyle(document.querySelector('.expand svg')).opacity === '1')
    await p.evaluate(() => {
      const animate = Element.prototype.animate
      window.zooms = []
      Element.prototype.animate = function (frames, options) {
        const a = animate.call(this, frames, options)
        if (options?.id !== 'window-zoom') return a
        const result = { frames: [], start: performance.now(), from: frames[0].transform }
        window.zooms.push(result)
        let prev = result.start
        function sample() {
          const t = performance.now()
          result.frames.push(Math.round(t - prev))
          prev = t
          if (a.playState === 'running') requestAnimationFrame(sample)
          else result.end = a.playState
        }
        requestAnimationFrame(sample)
        return a
      }
    })
    assert.deepEqual(
      await bar.locator('svg').evaluateAll((ns) => ns.map((n) => getComputedStyle(n).opacity)),
      ['1', '1', '1'],
    )
    await p.screenshot({ path: output + '/hover.png', clip: { x: 0, y: 0, width: 300, height: 78 } })
    await bar.locator('.expand').click()
    await waitForHost(p, () => window.__TAURI__.window.getCurrentWindow().isFullscreen())
    await p.waitForSelector('.expand[aria-pressed=true]')
    await bar.locator('.expand').click()
    await waitForHost(p, async () => !(await window.__TAURI__.window.getCurrentWindow().isFullscreen()))
    await p.waitForSelector('.expand[aria-pressed=false]')
    await p.keyboard.down('Alt')
    await bar.locator('.expand').click({ modifiers: ['Alt'] })
    await p.keyboard.up('Alt')
    await waitForHost(p, () => window.__TAURI__.window.getCurrentWindow().isMaximized())
    await bar.locator('.expand').click({ modifiers: ['Alt'] })
    await waitForHost(p, async () => !(await window.__TAURI__.window.getCurrentWindow().isMaximized()))
    await p.locator('form.search input').focus()
    await p.keyboard.press('F11')
    await p.waitForSelector('.expand[aria-pressed=true]')
    await p.keyboard.press('Escape')
    await p.waitForSelector('.expand[aria-pressed=false]')
    await p.waitForTimeout(1400)
    assert.equal(await p.locator('.mini, .island, [data-mini-button]').count(), 0)
    const series = await p.evaluate(() => window.zooms)
    assert(series.length >= 2 && series.some((a) => a.end === 'finished'), JSON.stringify(series))
    assert.equal(await p.locator('.shell').evaluate((n) => getComputedStyle(n).transform), 'none')
    console.log('Zoom frames in ms', series.map((a) => [a.end, a.frames.length, Math.max(...a.frames)]))
    await p.emulateMedia({ reducedMotion: 'reduce' })
    await p.locator('.shell[data-still]').waitFor()
    await p.keyboard.press('F11')
    await p.waitForSelector('.expand[aria-pressed=true]')
    await p.keyboard.press('Escape')
    await p.waitForSelector('.expand[aria-pressed=false]')
    assert.equal(await p.evaluate(() => window.zooms.length), series.length)
    await p.emulateMedia({ reducedMotion: 'no-preference' })
    const session = await p.context().newCDPSession(p)
    for (const [width, height] of [
      [870, 600],
      [1110, 740],
      [1330, 875],
    ]) {
      await session.send('Emulation.setDeviceMetricsOverride', {
        width,
        height,
        deviceScaleFactor: 1,
        mobile: false,
      })
      await p.mouse.move(640, 66)
      await p.waitForTimeout(500)
      const overflow = await p.evaluate(() =>
        [...document.querySelectorAll('main,footer,.bar,.windowBtns')]
          .filter((n) => n.scrollWidth > n.clientWidth + 3)
          .map((n) => n.className),
      )
      await p.screenshot({ path: output + '/size-' + width + '.png' })
      assert.deepEqual(overflow, [])
    }
    await session.send('Emulation.clearDeviceMetricsOverride')
    await bar.locator('.hide').click()
    await waitForHost(p, () => window.__TAURI__.window.getCurrentWindow().isMinimized())
    const closed = p.waitForEvent('close', { timeout: 8000 })
    await bar
      .locator('.stop')
      .evaluate((b) => b.click())
      .catch(() => {})
    await closed
    console.log('PASS window actions, animated zoom, reduced motion, 870/1110/1330 layouts')
  },
  { exe: process.env.TEST_EXE },
)
