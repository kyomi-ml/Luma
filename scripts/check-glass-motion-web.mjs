// Run after npm run build. A fresh, muted Chrome profile and synthetic bridge only.
import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'

function bridge() {
  document.addEventListener('fabric-ready', () => { window.fabricSettled = true }, { once: true })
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
  // The rail uses CSS, SVG and Canvas 2D. Keep testing it on hosts without WebGL.
  args: ['--mute-audio', '--disable-background-networking'],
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
  // The account row shares the sidebar surface, including during a press.
  const profile = page.locator('aside .profile')
  const profilePaint = () =>
    profile.evaluate(async (button) => {
      button.getBoundingClientRect()
      await Promise.allSettled(button.getAnimations().map((animation) => animation.finished))
      const style = getComputedStyle(button)
      return [style.backgroundColor, style.backgroundImage, style.scale, style.transform]
    })
  const clearRow = ['rgba(0, 0, 0, 0)', 'none', 'none', 'none']
  assert.deepEqual(await profilePaint(), clearRow)
  await profile.hover()
  assert.deepEqual(await profilePaint(), clearRow, 'Hover must not paint an account rectangle')
  await page.mouse.down()
  assert.deepEqual(await profilePaint(), clearRow, 'Press must leave the divider fixed')
  await page.mouse.move(400, 400)
  await page.mouse.up()
  const glass = () =>
    page.locator('.shell').evaluate((shell) => {
      const brush = document.createElement('canvas').getContext('2d')
      return [getComputedStyle(shell, '::before'), getComputedStyle(shell.querySelector('footer.panel'))]
        .map((style) => {
          brush.clearRect(0, 0, 1, 1)
          brush.fillStyle = style.backgroundColor
          brush.fillRect(0, 0, 1, 1)
          return [brush.getImageData(0, 0, 1, 1).data[3], style.backgroundImage, style.backdropFilter !== 'none']
        })
    })
  // An active WebGL frame already includes rail frosting. The CSS fallback
  // must return if that surface goes away, while the footer stays independent.
  await page.waitForFunction(() => window.fabricSettled)
  const ready = await page.locator('.fabric canvas[data-pane-ready]').count()
  assert.deepEqual(await glass(), [[0, 'none', !ready], [0, 'none', true]])
  if (ready) {
    const canvas = page.locator('.fabric canvas')
    await canvas.evaluate((el) => el.removeAttribute('data-pane-ready'))
    assert.deepEqual(await glass(), [[0, 'none', true], [0, 'none', true]])
    await canvas.evaluate((el) => el.toggleAttribute('data-pane-ready', true))
    assert.deepEqual(await glass(), [[0, 'none', false], [0, 'none', true]])
  }
  // Sample a clear strip across the final tab, playlists, settings and
  // profile. The cursor stays parked outside the sidebar past the 900 ms
  // idle threshold. Do not mask out former one-pixel divider positions.
  const bottomTab = await items.last().boundingBox()
  const account = await profile.boundingBox()
  const strip = {
    x: Math.floor(account.x + account.width - 53),
    y: Math.round(bottomTab.y),
    width: 23,
    height: Math.floor(account.y + account.height - bottomTab.y - 5),
  }
  await page.waitForTimeout(1100)
  let worst = 0
  for (let frame = 0; frame < 12; frame++) {
    const pixels = await page.screenshot({ clip: strip })
    const jump = await page.evaluate(async (source) => {
      const img = new Image()
      img.src = 'data:image/png;base64,' + source
      await img.decode()
      const canvas = document.createElement('canvas')
      const w = canvas.width = img.width
      const h = canvas.height = img.height
      const ctx = canvas.getContext('2d')
      ctx.drawImage(img, 0, 0)
      const data = ctx.getImageData(0, 0, w, h).data
      let step = 0
      let last
      for (let row = 0; row < h; row++) {
        let sum = 0
        for (let x = 0; x < w; x++) sum += data[(row * w + x) * 4]
        if (row) step = Math.max(step, Math.abs(sum - last) / w)
        last = sum
      }
      return step
    }, pixels.toString('base64'))
    worst = Math.max(worst, jump)
    await page.waitForTimeout(70)
  }
  assert(worst < 6, 'Horizontal seam across idle sidebar: ' + worst.toFixed(2))
  console.log('PASS stationary cursor, maximum adjacent row change', worst.toFixed(2))
  const media = await page.context().newCDPSession(page)
  await media.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-transparency', value: 'reduce' }] })
  assert.deepEqual(await glass(), [[255, 'none', false], [255, 'none', false]])
  await media.send('Emulation.setEmulatedMedia', { features: [] })
  await media.detach()
  const centres = () =>
    items.evaluateAll((els) =>
      els.map((el) => {
        const { x, y, width, height } = el.getBoundingClientRect()
        return [x + width / 2, y + height / 2]
      }),
    )
  const resize = async (width, height) => {
    await page.setViewportSize({ width, height })
    // Reading offsetWidth can force layout before the rail's ResizeObserver runs.
    // Cross that delivery and a paint without waiting for any particular coordinates.
    const measured = await tabs.evaluate(
      (root) =>
        new Promise((resolve) => {
          const observer = new ResizeObserver(() => {
            observer.disconnect()
            requestAnimationFrame(() => resolve(root.offsetWidth))
          })
          observer.observe(root)
        }),
    )
    assert(width === 870 ? measured < 100 : measured > 100, 'Rail width after resize: ' + measured)
  }
  const duringDrag = (ms) =>
    pill.evaluate(async (base, budget) => {
      // Match rail.tick: the spring advances by 1/120 s initially, then up to
      // 50 ms per frame. A stalled renderer must not spend that budget asleep.
      const start = performance.now()
      let elapsed = 0
      let last
      do {
        const now = await new Promise(requestAnimationFrame)
        elapsed += last == null ? 1000 / 120 : Math.min(now - last, 50)
        last = now
      } while (elapsed < budget || last - start < budget)
      return base.getBoundingClientRect().toJSON()
    }, ms)
  const rest = async (item, hold = 0) => {
    const label = await items.nth(item).getAttribute('aria-label')
    // Sample both boxes in the same frame. Once motion ends, a late shift or a
    // second animation must fail even if the lens eventually returns to the row.
    await page.waitForFunction(
      () => !document.querySelector('.libraryTabs').hasAttribute('data-glass-moving'),
    )
    const frames = await tabs.evaluate(async (root, duration) => {
      const start = performance.now()
      const frames = []
      for (;;) {
        const row = root.querySelector('[aria-checked=true]')
        const base = root.querySelector('[data-glass-base]')
        frames.push({
          label: row.getAttribute('aria-label'),
          visible: base.checkVisibility({ opacityProperty: true, visibilityProperty: true }),
          expected: row.getBoundingClientRect().toJSON(),
          actual: base.getBoundingClientRect().toJSON(),
          animations: base.getAnimations().length,
          moving: root.hasAttribute('data-glass-moving'),
          traveling: root.hasAttribute('data-glass-traveling'),
          highlight: getComputedStyle(row.querySelector('[data-glass-highlight]')).opacity,
        })
        if (performance.now() - start >= duration) return frames
        await new Promise(requestAnimationFrame)
      }
    }, hold)
    for (const frame of frames) {
      const { actual, expected } = frame
      assert.equal(frame.label, label)
      assert.equal(frame.visible, true)
      for (const key of ['x', 'y', 'width', 'height']) {
        assert(Math.abs(actual[key] - expected[key]) < 0.51, key + ' ' + actual[key] + ' vs ' + expected[key])
      }
      assert.equal(frame.animations, 0)
      assert.equal(frame.moving, false)
      assert.equal(frame.traveling, false)
      assert.equal(frame.highlight, '0')
    }
  }

  await rest(0)
  const xy = await centres()
  const last = xy.length - 1
  assert.equal(await items.nth(last).getAttribute('aria-label'), 'Мои файлы')
  assert.equal(await tabs.getByRole('radio', { name: 'Плейлисты', exact: true }).count(), 0)
  await page.mouse.click(...xy[1])
  await rest(1)
  const prompt = page.getByRole('button', { name: 'Ввести запрос' })
  await prompt.hover()
  assert.deepEqual(await prompt.evaluate((button) => {
    const style = getComputedStyle(button)
    return [style.boxShadow, style.borderTopWidth, style.backdropFilter, !!button.querySelector('feDisplacementMap')]
  }), ['none', '0px', 'none', false], 'Page actions must not paint a second displaced edge')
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
  await resize(870, 645)
  await rest(1)
  await page.evaluate(() => {
    document.querySelector('.shell').style.removeProperty('transform')
    window.acknowledgeWindow({ changed: true })
  })
  await page.waitForFunction(() => !document.documentElement.hasAttribute('data-window-zoom'))
  await rest(1, 1050)
  await resize(1180, 800)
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
  for (const width of [870, 1180, 870, 1180]) await resize(width, 800)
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
  const followed = await duringDrag(210)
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
  await page.mouse.move(...xy[last], { steps: 16 })
  const moving = await duringDrag(190)
  assert(Math.abs(moving.y + moving.height / 2 - xy[last][1]) < 4)
  const reads = await page.evaluate(() => window.rowReads)
  assert(reads <= xy.length * 3, 'Repeated option measurement on drag: ' + reads)
  await page.mouse.up()
  await rest(last)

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
  for (let i = 0; i < 24; i++) await page.mouse.click(...xy[i % 2 ? last : 1])
  await session.send('Emulation.setCPUThrottlingRate', { rate: 1 })
  await rest(last)
  const stretch = await page.evaluate(() => {
    window.stretch.done = true
    return window.stretch
  })
  assert(
    stretch.measured > 0 && stretch.measured <= stretch.max,
    'Invalid stretch on reversal: ' + JSON.stringify(stretch),
  )
  await rest(last, 1100)
  await selected.press('ArrowUp')
  await rest(last - 1)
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
