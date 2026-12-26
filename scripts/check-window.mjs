import { launch } from './host-test.mjs'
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
    assert.deepEqual(
      await bar.locator('svg').evaluateAll((ns) => ns.map((n) => getComputedStyle(n).opacity)),
      ['1', '1', '1'],
    )
    await p.screenshot({ path: output + '/hover.png', clip: { x: 0, y: 0, width: 300, height: 78 } })
    await bar.locator('.expand').click()
    await p.waitForFunction(() => window.__TAURI__.window.getCurrentWindow().isFullscreen())
    await p.waitForSelector('.expand[aria-pressed=true]')
    await bar.locator('.expand').click()
    await p.waitForFunction(async () => !(await window.__TAURI__.window.getCurrentWindow().isFullscreen()))
    await p.waitForSelector('.expand[aria-pressed=false]')
    await p.keyboard.down('Alt')
    await bar.locator('.expand').click({ modifiers: ['Alt'] })
    await p.keyboard.up('Alt')
    await p.waitForFunction(() => window.__TAURI__.window.getCurrentWindow().isMaximized())
    await bar.locator('.expand').click({ modifiers: ['Alt'] })
    await p.waitForFunction(async () => !(await window.__TAURI__.window.getCurrentWindow().isMaximized()))
    await p.locator('form.search input').focus()
    await p.keyboard.press('F11')
    await p.waitForSelector('.expand[aria-pressed=true]')
    await p.keyboard.press('Escape')
    await p.waitForSelector('.expand[aria-pressed=false]')
    await p.getByTitle('Мини-плеер', { exact: true }).click()
    await p.locator('.mini .windowBtns').waitFor()
    await p.waitForFunction(() => innerHeight < 150 && innerWidth <= 540)
    await p.mouse.move(1, 1)
    const wing = p.locator('.islandWing svg').first()
    await p.locator('.island').hover()
    await p.waitForFunction(() => getComputedStyle(document.querySelector('.islandWing svg')).transform === 'none')
    await p.mouse.move(1, 1)
    await p.keyboard.press('Tab')
    await p.waitForFunction(() => document.activeElement?.closest('.island') != null)
    await p.waitForFunction(() => getComputedStyle(document.querySelector('.islandWing svg')).transform === 'none')
    await p.waitForTimeout(550)
    await p.screenshot({ path: output + '/mini.png' })
    await p.getByTitle('Развернуть плеер', { exact: true }).click()
    await bar.waitFor()
    await p.waitForFunction(() => document.activeElement?.hasAttribute('data-mini-button'))
    await p.getByTitle('Мини-плеер', { exact: true }).click()
    await p.locator('.island').waitFor()
    await p.emulateMedia({ reducedMotion: 'reduce' })
    await p.locator('.shell[data-still]').waitFor()
    assert.equal(await wing.evaluate((n) => getComputedStyle(n).transitionDuration), '0s')
    await p.keyboard.press('Escape')
    await bar.waitFor()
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
    await p.waitForFunction(() => window.__TAURI__.window.getCurrentWindow().isMinimized(), null, {
      polling: 100,
    })
    const closed = p.waitForEvent('close', { timeout: 8000 })
    await bar
      .locator('.stop')
      .evaluate((b) => b.click())
      .catch(() => {})
    await closed
    console.log('PASS window actions, mini, 870/1110/1330 layouts')
  },
  { exe: process.env.TEST_EXE },
)
