import { launch, waitForHost } from './host-test.mjs'
import assert from 'node:assert/strict'
import { mkdirSync } from 'node:fs'
import { execFileSync } from 'node:child_process'
import { resolve } from 'node:path'

const output = '.cache/qa060'
mkdirSync(output, { recursive: true })
await launch(
  async (p, _context, _profile, pid) => {
    const session = await p.context().newCDPSession(p)
    if (process.argv.includes('--stress')) {
      await session.send('Emulation.setCPUThrottlingRate', { rate: 4 })
      console.log('CPU throttling 4x on the tested WebView only')
    }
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
      window.zooms = []
      const bounds = () => [screenX, screenY, innerWidth, innerHeight]
      window.original = bounds()
      window.startMotionProbe = () => {
        const probe = { sizes: [], frames: [], from: bounds(), previous: performance.now(), layers: 0 }
        window.zooms.push(probe)
        const shell = document.querySelector('.shell')
        const sample = () => {
          if (probe.stopped) return
          const now = performance.now()
          probe.frames.push(Math.round(now - probe.previous))
          probe.previous = now
          if (shell.getAnimations().length) probe.layers++
          requestAnimationFrame(sample)
        }
        requestAnimationFrame(sample)
      }
      addEventListener('resize', () => {
        const probe = window.zooms.at(-1)
        if (probe && !probe.stopped) probe.sizes.push([innerWidth, innerHeight])
      })
      window.phases = []
      for (const event of ['window-zoom-start', 'window-zoom-end'])
        addEventListener(event, () =>
          window.phases.push(document.documentElement.hasAttribute('data-window-zoom')),
        )
    })
    const settled = async () => {
      await p.waitForFunction(() => !document.documentElement.hasAttribute('data-window-zoom'))
      await p.waitForTimeout(1050)
      const probe = await p.evaluate(() => {
        const probe = window.zooms.at(-1)
        probe.stopped = true
        probe.final = [screenX, screenY, innerWidth, innerHeight]
        return probe
      })
      assert.equal(probe.layers, 0, 'WebView was scaled while the desktop compositor moved the window')
      assert(
        probe.sizes.every((s) => s[0] === probe.final[2] && s[1] === probe.final[3]),
        'Intermediate WebView layout: ' + JSON.stringify(probe.sizes),
      )
      const samples = probe.frames.sort((a, b) => a - b)
      console.log(
        'Window bounds, WebView frames, p95 and max gap (ms)',
        probe.from,
        probe.final,
        samples.length,
        samples[Math.floor(samples.length * 0.95)],
        samples.at(-1),
      )
    }
    assert.deepEqual(
      await bar.locator('svg').evaluateAll((ns) => ns.map((n) => getComputedStyle(n).opacity)),
      ['1', '1', '1'],
    )
    await p.screenshot({ path: output + '/hover.png', clip: { x: 0, y: 0, width: 300, height: 78 } })
    await p.evaluate(() => window.startMotionProbe())
    await bar.locator('.expand').click()
    await waitForHost(p, () => window.__TAURI__.window.getCurrentWindow().isFullscreen())
    await p.waitForSelector('.expand[aria-pressed=true]')
    await settled()
    await p.evaluate(() => window.startMotionProbe())
    await bar.locator('.expand').click()
    await waitForHost(p, async () => !(await window.__TAURI__.window.getCurrentWindow().isFullscreen()))
    await p.waitForSelector('.expand[aria-pressed=false]')
    await settled()
    assert.deepEqual(
      await p.evaluate(() => window.zooms.at(-1).final),
      await p.evaluate(() => window.original),
    )
    assert.deepEqual(await p.evaluate(() => window.phases), [true, false, true, false])
    await p.keyboard.down('Alt')
    await bar.locator('.expand').click({ modifiers: ['Alt'] })
    await p.keyboard.up('Alt')
    await waitForHost(p, () => window.__TAURI__.window.getCurrentWindow().isMaximized())
    await p.keyboard.press('F11')
    await waitForHost(p, () => window.__TAURI__.window.getCurrentWindow().isFullscreen())
    await p.keyboard.press('Escape')
    await waitForHost(p, async () => !(await window.__TAURI__.window.getCurrentWindow().isFullscreen()))
    assert(await p.evaluate(() => window.__TAURI__.window.getCurrentWindow().isMaximized()))
    await bar.locator('.expand').click({ modifiers: ['Alt'] })
    await waitForHost(p, async () => !(await window.__TAURI__.window.getCurrentWindow().isMaximized()))
    await p.locator('form.search input').focus()
    await p.keyboard.press('F11')
    await p.waitForSelector('.expand[aria-pressed=true]')
    await p.keyboard.press('Escape')
    await p.waitForSelector('.expand[aria-pressed=false]')
    await p.waitForTimeout(1400)
    assert.equal(await p.locator('.mini, .island, [data-mini-button]').count(), 0)
    await p.evaluate(() =>
      Promise.all(Array.from({ length: 8 }, () => window.music.call('window', 'toggleFullscreen'))),
    )
    await p.waitForFunction(() => !document.documentElement.hasAttribute('data-window-zoom'))
    await p.waitForTimeout(1100)
    assert.deepEqual(
      await p.evaluate(() => [screenX, screenY, innerWidth, innerHeight]),
      await p.evaluate(() => window.original),
    )
    assert.deepEqual(
      await p.evaluate(async () => {
        const w = window.__TAURI__.window.getCurrentWindow()
        return [await w.isMaximized(), await w.isFullscreen()]
      }),
      [false, false],
    )
    const phases = await p.evaluate(() => window.phases)
    assert(phases.length % 2 === 0 && phases.every((value, i) => value === !(i % 2)))
    assert.equal(await p.locator('.shell').evaluate((n) => getComputedStyle(n).transform), 'none')
    await p.emulateMedia({ reducedMotion: 'reduce' })
    await p.locator('.shell[data-still]').waitFor()
    await p.keyboard.press('F11')
    await p.waitForSelector('.expand[aria-pressed=true]')
    await p.keyboard.press('Escape')
    await p.waitForSelector('.expand[aria-pressed=false]')
    assert.deepEqual(await p.evaluate(() => window.phases), phases)
    await p.emulateMedia({ reducedMotion: 'no-preference' })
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
    await waitForHost(p, () => document.documentElement.hasAttribute('data-window-zoom'))
    // Restore only the test process. Do not send global keys, activate a
    // desktop or match a window by title.
    const restore = () =>
      execFileSync(
        'pwsh',
        [
          '-NoProfile',
          '-File',
          'scripts/restore-test-window.ps1',
          String(pid),
          resolve(process.env.TEST_EXE || 'release/noctlume-x64/noctlume.exe'),
        ],
        { windowsHide: true },
      )
    restore()
    await waitForHost(p, async () => !(await window.__TAURI__.window.getCurrentWindow().isMinimized()))
    await p.waitForFunction(() => !document.documentElement.hasAttribute('data-window-zoom'))
    assert.deepEqual(
      await p.evaluate(() => [screenX, screenY, innerWidth, innerHeight]),
      await p.evaluate(() => window.original),
    )
    const hasTray = await p.evaluate(async () => (await window.music.call('startupStatus')).tray)
    assert.equal(typeof hasTray, 'boolean')
    console.log('Close destination', hasTray ? 'Explorer tray' : 'taskbar fallback')
    await p.evaluate(() => window.music.call('tray', true))
    await bar.locator('.stop').click()
    if (hasTray) await waitForHost(p, async () => !(await window.__TAURI__.window.getCurrentWindow().isVisible()))
    else await waitForHost(p, async () => {
      const w = window.__TAURI__.window.getCurrentWindow()
      return (await w.isVisible()) && (await w.isMinimized())
    })
    await p.waitForTimeout(420)
    assert(await p.evaluate(() => document.documentElement.hasAttribute('data-window-zoom')))
    // This recovery command reveals the same window and resets close-to-tray.
    await p.evaluate(() => window.music.call('showSaveError'))
    await waitForHost(p, () => window.__TAURI__.window.getCurrentWindow().isVisible())
    await p.waitForFunction(() => !document.documentElement.hasAttribute('data-window-zoom'))
    // A profile transition exits fullscreen and reloads the document. Neither
    // operation may raise a background window, lose its bounds or resume drawing.
    const original = await p.evaluate(() => window.original)
    for (const op of ['min', 'tray']) {
      await bar.locator('.expand').click()
      await waitForHost(p, () => window.__TAURI__.window.getCurrentWindow().isFullscreen())
      await p.waitForFunction(() => !document.documentElement.hasAttribute('data-window-zoom'))
      await p.evaluate((op) => window.music.call('window', op), op)
      const hidden = async () => {
        await waitForHost(p, () => document.documentElement.hasAttribute('data-window-zoom'))
        assert.deepEqual(
          await p.evaluate(async () => {
            const w = window.__TAURI__.window.getCurrentWindow()
            return [await w.isVisible(), await w.isMinimized()]
          }),
          [op === 'min' || !hasTray, op === 'min' || !hasTray],
        )
      }
      await hidden()
      await p.evaluate(() => window.music.call('window', 'exitFullscreen'))
      await p.waitForTimeout(380)
      await hidden()
      await p.reload({ waitUntil: 'domcontentloaded' })
      await waitForHost(p, () => !!document.querySelector('main'), null, { timeout: 30000 })
      await hidden()
      if (op === 'min') restore()
      else await p.evaluate(() => window.music.call('showSaveError'))
      await waitForHost(p, async () => {
        const w = window.__TAURI__.window.getCurrentWindow()
        return (await w.isVisible()) && !(await w.isMinimized()) && !(await w.isFullscreen())
      })
      await p.waitForFunction(() => !document.documentElement.hasAttribute('data-window-zoom'))
      await p.waitForTimeout(1100)
      assert.deepEqual(await p.evaluate(() => [screenX, screenY, innerWidth, innerHeight]), original)
    }
    const closed = p.waitForEvent('close', { timeout: 8000 })
    await bar
      .locator('.stop')
      .evaluate((b) => b.click())
      .catch(() => {})
    await closed
    console.log(
      'PASS window actions, single resize, reduced motion, 870/1110/1330 layouts, minimize, tray and restore',
    )
  },
  { exe: process.env.TEST_EXE },
)
