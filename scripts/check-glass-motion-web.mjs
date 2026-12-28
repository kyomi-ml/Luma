// Run after npm run build. A fresh, muted Chrome profile and synthetic bridge only.
import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { graphicsTestArgs } from './graphics-test-options.mjs'
import { origin, serve } from './web-audio-fixture.mjs'

function bridge() {
  const account = { uid: '123', name: 'Test' }
  const state = { settings: { language: 'ru', sounds: false, updates: false }, volume: 0 }
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen() {} },
    core: {
      async invoke(method, { name, args }) {
        switch (name) {
          case 'init':
            return location.origin + '/'
          case 'window':
            return new Promise((resolve) => {
              window.acknowledgeWindow = resolve
            })
          case 'profileOpen':
            return { epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [], account }
          case 'account':
            return account
          case 'playlists':
            return { items: [] }
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite':
            Object.assign(state, args[0].value)
            return
          case 'chart':
          case 'favorites':
            return []
          case 'cloud':
            return { connected: false, local: [], cached: [] }
          case 'device':
            return { id: 'test', name: 'Muted' }
          default:
            return null
        }
      },
    },
  }
}

const browser = await chromium.launch({
  ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
  headless: true,
  args: graphicsTestArgs,
})

try {
  const page = await browser.newPage({ viewport: { width: 1180, height: 800 }, serviceWorkers: 'block' })
  const errors = []
  page.on('pageerror', (err) => errors.push(err.message))
  page.setDefaultTimeout(7500)
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.addInitScript(bridge)
  await page.goto(origin)
  const tabs = page.locator('.libraryTabs')
  const items = tabs.getByRole('radio')
  const selected = tabs.locator('[aria-checked=true]')
  const pill = tabs.locator('[data-glass-base]')
  await pill.waitFor()
  const centres = () =>
    items.evaluateAll((els) =>
      els.map((el) => {
        const { x, y, width, height } = el.getBoundingClientRect()
        return [x + width / 2, y + height / 2]
      }),
    )
  const rest = async (item) => {
    await page.waitForFunction(
      () => !document.querySelector('.libraryTabs').hasAttribute('data-glass-moving'),
    )
    assert.equal(await selected.getAttribute('aria-label'), await items.nth(item).getAttribute('aria-label'))
    const expected = await selected.boundingBox()
    const actual = await pill.boundingBox()
    for (const key of ['x', 'y', 'width', 'height']) {
      assert(Math.abs(actual[key] - expected[key]) < 0.51, key + ' ' + actual[key] + ' vs ' + expected[key])
    }
    assert.equal(await pill.evaluate((el) => el.getAnimations().length), 0)
    assert.equal(await tabs.getAttribute('data-glass-traveling'), null)
    assert.equal(
      await selected.locator('[data-glass-highlight]').evaluate((el) => getComputedStyle(el).opacity),
      '0',
    )
  }

  await rest(0)
  const xy = await centres()
  await page.mouse.click(...xy[1])
  await rest(1)
  // Reflow while the WebView's parent is transforming must not size the lens in screen pixels.
  await page.evaluate(() => {
    document.body.dispatchEvent(
      new KeyboardEvent('keydown', { code: 'F11', bubbles: true, cancelable: true }),
    )
    document.querySelector('.shell').style.transform = 'translate(21px, 42px) scale(.7, .65)'
  })
  await page.waitForFunction(
    () => window.acknowledgeWindow && document.documentElement.hasAttribute('data-window-zoom'),
  )
  await page.setViewportSize({ width: 870, height: 645 })
  await page.waitForFunction(() => document.querySelector('.libraryTabs').offsetWidth < 100)
  await page.waitForTimeout(100)
  await rest(1)
  await page.evaluate(() => {
    document.querySelector('.shell').style.removeProperty('transform')
    window.acknowledgeWindow({ changed: true })
  })
  await page.waitForFunction(() => !document.documentElement.hasAttribute('data-window-zoom'))
  await page.waitForTimeout(1050)
  await rest(1)
  await page.setViewportSize({ width: 1180, height: 800 })
  await page.waitForFunction(() => document.querySelector('.libraryTabs').offsetWidth > 100)
  await page.waitForTimeout(100)
  await rest(1)

  // A blur may never be followed by a pointerup. A late release must not choose another row.
  await page.mouse.move(...xy[1])
  await page.mouse.down()
  await page.mouse.move(...xy[5], { steps: 5 })
  await page.evaluate(() => window.dispatchEvent(new Event('blur')))
  await rest(1)
  await page.mouse.up()
  await rest(1)

  // Changing compact mode during a drag must release the old pointer and
  // measure the new geometry, even if the pointerup comes after several resizes.
  await page.mouse.move(...xy[1])
  await page.mouse.down()
  await page.mouse.move(...xy[5], { steps: 4 })
  for (const width of [870, 1180, 870, 1180]) {
    await page.setViewportSize({ width, height: 800 })
    await page.waitForFunction(
      (compact) => document.querySelector('.libraryTabs').offsetWidth < 100 === compact,
      width === 870,
    )
  }
  await page.mouse.up()
  await rest(1)

  // Stand still with the pointer down while the scroller moves the rail under it.
  await tabs.evaluate((root) => {
    Object.assign(root.parentElement.style, { height: '146px', overflow: 'auto', scrollbarWidth: 'none' })
  })
  const scrolled = await centres()
  await page.mouse.move(...scrolled[1])
  await page.mouse.down()
  await tabs.evaluate((root, offset) => {
    root.parentElement.scrollTop = offset
  }, scrolled[4][1] - scrolled[1][1])
  await page.waitForTimeout(210)
  const followed = await pill.boundingBox()
  assert(Math.abs(followed.y + followed.height / 2 - scrolled[1][1]) < 4)
  await page.mouse.up()
  await rest(4)
  await tabs.evaluate((root) => root.parentElement.removeAttribute('style'))
  await page.mouse.click(...xy[1])
  await rest(1)

  // Reads must be bounded by the number of rows, not the number of moves or display frames.
  await tabs.evaluate((root) => {
    const original = Element.prototype.getBoundingClientRect
    window.rowReads = 0
    for (const el of root.querySelectorAll('[role=radio]')) {
      el.getBoundingClientRect = function () {
        window.rowReads++
        return original.call(this)
      }
    }
  })
  await page.mouse.move(...xy[1])
  await page.mouse.down()
  await page.mouse.move(...xy[6], { steps: 16 })
  await page.waitForTimeout(190)
  const moving = await pill.boundingBox()
  assert(Math.abs(moving.y + moving.height / 2 - xy[6][1]) < 4)
  const reads = await page.evaluate(() => window.rowReads)
  assert(reads <= xy.length * 3, 'Repeated option measurement on drag: ' + reads)
  await page.mouse.up()
  await rest(6)

  const session = await page.context().newCDPSession(page)
  await session.send('Emulation.setCPUThrottlingRate', { rate: 4 })
  await tabs.evaluate((root) => {
    const base = root.querySelector('[data-glass-base]')
    const max = root.querySelector('[aria-checked=true]').getBoundingClientRect().height * 1.201
    window.stretch = { max, measured: 0 }
    requestAnimationFrame(function tick() {
      window.stretch.measured = Math.max(window.stretch.measured, base.getBoundingClientRect().height)
      if (!window.stretch.done) requestAnimationFrame(tick)
    })
  })
  for (let i = 0; i < 24; i++) await page.mouse.click(...xy[i % 2 ? 6 : 1])
  await session.send('Emulation.setCPUThrottlingRate', { rate: 1 })
  await rest(6)
  const stretch = await page.evaluate(() => {
    window.stretch.done = true
    return window.stretch
  })
  assert(stretch.measured <= stretch.max, 'Cumulative stretch on reversal: ' + JSON.stringify(stretch))
  await page.waitForTimeout(1100)
  await rest(6)
  await selected.press('ArrowUp')
  await rest(5)
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await pill.waitFor({ state: 'detached' })
  await items.nth(1).click()
  assert.equal(
    await selected.locator('[data-glass-highlight]').evaluate((el) => getComputedStyle(el).opacity),
    '1',
  )
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await pill.waitFor()
  await rest(1)
  assert.deepEqual(errors, [])
  console.log(
    'PASS window transform, blur, resize during drag, scroll, drag (' +
      reads +
      ' row reads), 24 reversals at 4×, settle + 1s, keyboard and reduced motion',
  )
} finally {
  await browser.close()
}
