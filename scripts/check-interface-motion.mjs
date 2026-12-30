import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { graphicsTestArgs, holdWindowFrames } from './graphics-test-options.mjs'
import { origin, serve } from './web-audio-fixture.mjs'

// A silent profile. Run against the same production styles as WebView2.
const browser = await chromium.launch({ ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }), headless: true, args: graphicsTestArgs })
try {
  const page = await browser.newPage({ viewport: { width: 1160, height: 780 } })
  const errors = []
  page.on('pageerror', (err) => errors.push(err.message))
  await page.route('**/*', serve)
  await page.addInitScript(() => {
    const send = Worker.prototype.postMessage
    Worker.prototype.postMessage = function (message, ...args) {
      if (message?.layout?.rail) window.glassRail = message.layout.rail
      return send.call(this, message, ...args)
    }
    const state = { settings: { language: 'ru', updates: false }, volume: 0 }
    window.calls = []
    let fullscreen = false
    window.__TAURI__ = {
      window: { getCurrentWindow: () => ({ isFullscreen: async () => fullscreen, startDragging() {} }) },
      event: {
        listen(_, callback) {
          window.sendEvent = (event, data) => callback({ payload: { event, data } })
        },
      },
      core: {
        async invoke(_, { name, args }) {
          switch (name) {
            case 'init':
              return location.origin + '/'
            case 'profileOpen':
              return { epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [] }
            case 'storageRead':
              return structuredClone(state)
            case 'storageWrite':
              return Object.assign(state, structuredClone(args[0].value))
            case 'versions':
              return { tracks: {}, albums: {}, count: 0 }
            case 'device':
              return { id: 'test', name: 'Test' }
            case 'chart':
            case 'favorites':
              return []
            case 'listenSummary':
              return { ms: 0 }
            case 'window': {
              const [op, animate] = args
              const call = { op, animate, frozen: document.documentElement.hasAttribute('data-window-zoom') }
              window.calls.push(call)
              await new Promise((ok) => setTimeout(ok, 14))
              if (window.fail) throw new Error('test')
              if (op === 'min') window.sendEvent('window-suspended', true)
              if (op === 'exitFullscreen' && !fullscreen) return { changed: false }
              if (op === 'exitFullscreen') {
                fullscreen = false
                window.sendEvent('fullscreen', false)
              }
              if (op === 'toggleFullscreen') {
                fullscreen = !fullscreen
                window.sendEvent('fullscreen', fullscreen)
              }
              return { changed: true, native: true }
            }
          }
        },
      },
    }
  })
  await page.goto(origin)
  await page.locator('.homeView').waitFor()
  await page.waitForFunction(() => window.sendEvent && !document.querySelector('.toast'))
  // Hold the first frame so even a busy runner can inspect the complete path.
  const hold = await page.addStyleTag({
    content: 'main, .toast, .inspector, dialog[open] { animation-play-state: paused !important }',
  })
  const sample = async (target, key) =>
    page.locator(target).evaluate((element, key) => {
      const animation = element.getAnimations().find((a) => a instanceof CSSAnimation)
      if (!animation) return []
      animation.pause()
      const result = []
      for (const point of [0, 0.1, 0.2, 0.5, 0.85, 1]) {
        animation.currentTime = point * animation.effect.getTiming().duration
        const rect = element.getBoundingClientRect()
        result.push(Math.round(key === 'x' ? rect.left + rect.width / 2 - innerWidth / 2 : rect[key]))
      }
      animation.finish()
      return result
    }, key)
  await page.evaluate(() => window.sendEvent('notice', 'Luma · 12345'))
  await page.locator('.toast').waitFor()
  const x = await sample('.toast', 'x')
  console.log('Toast center offsets', x)
  assert(x.length === 6 && x.every((v) => Math.abs(v) <= 1), 'The toast moves sideways while fading in')
  await page.locator('.customButton').click()
  const slide = await sample('.inspector', 'left')
  assert.equal(slide.length, 6)
  assert(
    slide[0] > slide.at(-1) && slide.every((v, i) => i === 0 || v <= slide[i - 1]),
    'The inspector changed direction on its way in',
  )
  await page.locator('.customize').getByText('Отмена', { exact: true }).click()
  await page.locator('.inspector').waitFor({ state: 'hidden' })
  await page.locator('aside .profile').click()
  const dialog = await sample('dialog[open]', 'x')
  assert(dialog.length === 6 && dialog.every((v) => Math.abs(v) <= 1), 'Profile dialog moved sideways')
  await page.keyboard.press('Escape')
  await page.locator('dialog[open]').waitFor({ state: 'hidden' })
  await page.locator('aside .bottom').getByRole('button', { name: 'Настройки', exact: true }).click()
  const y = await sample('main', 'top')
  console.log('Settings scrollport top', y)
  assert(
    y.length === 6 && y.every((n) => Math.abs(n - y[0]) <= 1),
    'The scrollport shifted during a route change',
  )
  await hold.evaluate((style) => style.remove())
  await page.locator('.prefsNav').getByText('Интерфейс', { exact: true }).click()
  const picker = page.getByLabel('Язык интерфейса')
  const bounds = await picker.boundingBox()
  const unchanged = async () => assert.deepEqual(await picker.boundingBox(), bounds, 'Picker anchor moved')
  for (let i = 0; i < 3; i++) {
    await picker.click()
    await page.locator('select:open').waitFor()
    await unchanged()
    await page.keyboard.press('Escape')
    await page.locator('select:open').waitFor({ state: 'hidden' })
    await unchanged()
    assert.equal(await picker.evaluate((s) => document.activeElement === s), true)
  }
  await page.waitForTimeout(1100)
  await unchanged()
  assert.equal(await page.locator('.sharedLens').evaluate((n) => +getComputedStyle(n).opacity), 0)
  console.log('PASS profile, inspector and rapid picker toggles with keyboard focus')
  // The compact player has a narrow rail, but settings has a full-width rail.
  // The background canvas keeps its dimensions when the rail is replaced.
  await page.setViewportSize({ width: 870, height: 645 })
  const checkRail = async (target) => {
    const rail = page.locator(target)
    await rail.waitFor()
    const { width } = await rail.boundingBox()
    await page.waitForFunction((w) => Math.abs(2 * window.glassRail?.[2] - w) < 1, width, { timeout: 5000 })
    return width
  }
  const wide = await checkRail('aside.prefsNav')
  await page.locator('aside .prefsBack').click()
  const compact = await checkRail('aside:not(.prefsNav)')
  assert(compact < wide)
  await page.locator('aside .bottom').getByRole('button', { name: 'Настройки', exact: true }).click()
  assert.equal(await checkRail('aside.prefsNav'), wide)
  console.log('PASS compact rail reflection at fixed window size', [wide, compact, wide])
  const bar = page.locator('.bar .windowBtns')
  await page.evaluate(() => {
    window.calls = []
  })
  await page.evaluate(() => {
    window.pairs = []
    for (const name of ['window-zoom-start', 'window-zoom-end'])
      addEventListener(name, () =>
        window.pairs.push(document.documentElement.hasAttribute('data-window-zoom')),
      )
  })
  const settled = () => page.waitForFunction(() => !document.documentElement.hasAttribute('data-window-zoom'))
  await page.evaluate(() =>
    Promise.all(Array.from({ length: 10 }, () => window.music.call('window', 'toggleFullscreen'))),
  )
  await settled()
  assert.equal(await bar.locator('.expand').getAttribute('aria-pressed'), 'false')
  assert.deepEqual(await page.evaluate(() => window.pairs), [true, false])
  assert(
    await page.evaluate(() => window.calls.length === 10 && window.calls.every((c) => c.frozen && c.animate)),
  )
  assert.equal(await page.locator('.shell').evaluate((n) => getComputedStyle(n).transform), 'none')
  await page.evaluate(holdWindowFrames)
  const heldThroughPaint = await page.evaluate(async () => {
    try {
      const request = (op) => window.music.call('window', op)
      await Promise.all([request('toggleFullscreen'), request('exitFullscreen'), request('exitFullscreen')])
      // A software-accelerated window can take more than 240 ms to present.
      await new Promise((resolve) => setTimeout(resolve, 320))
      const held = () => document.documentElement.hasAttribute('data-window-zoom')
      if (!held()) return false
      await window.testFrames.tick()
      if (!held()) return false
      // Restart the paint barrier after a late resize or a hidden WebView.
      window.dispatchEvent(new Event('resize'))
      await window.testFrames.tick()
      if (!held()) return false
      Object.defineProperty(document, 'hidden', { configurable: true, value: true })
      try {
        document.dispatchEvent(new Event('visibilitychange'))
        await window.testFrames.tick()
        await window.testFrames.tick()
        if (!held()) return false
      } finally {
        delete document.hidden
        document.dispatchEvent(new Event('visibilitychange'))
      }
      await window.testFrames.tick()
      return held()
    } finally {
      window.testFrames.restore()
    }
  })
  assert(heldThroughPaint, 'A repeated Escape resumed the glass before the new size was painted')
  await settled()
  await page.evaluate(async () => {
    window.fail = true
    try {
      await window.music.call('window', 'max')
    } catch {
      window.fail = false
    }
  })
  await settled()
  assert.equal(await page.evaluate(() => window.fail), false)
  await bar.locator('.hide').click()
  await page.waitForFunction(() => window.calls.at(-1)?.op === 'min')
  await page.waitForTimeout(380)
  assert.equal(await page.evaluate(() => document.documentElement.hasAttribute('data-window-zoom')), true)
  await page.evaluate(() => window.sendEvent('window-suspended', false))
  await settled()
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.locator('.shell[data-still]').waitFor()
  await page.keyboard.press('F11')
  await page.waitForFunction(() => window.calls.at(-1)?.op === 'toggleFullscreen')
  assert.equal(await page.evaluate(() => window.calls.at(-1).animate), false)
  assert.deepEqual(await page.evaluate(() => window.pairs), [
    true,
    false,
    true,
    false,
    true,
    false,
    true,
    false,
  ])
  assert.deepEqual(errors, [])
  console.log(
    'PASS centered toast, stable page, rapid reversals, failure, minimize, restore and reduced motion',
  )
} finally {
  await browser.close()
}
