import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { graphicsTestArgs } from './graphics-test-options.mjs'
import { installSettingsBridge } from './settings-fixture.mjs'
import { origin, serve } from './web-audio-fixture.mjs'

// The same lens must survive navigation, reversals, filtering and layout changes.
// Measure real frames, but don't impose the desktop GPU budget on software CI.
const browser = await chromium.launch({
  ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
  headless: true,
  args: graphicsTestArgs,
})
try {
  const page = await browser.newPage({
    viewport: { width: 1180, height: 800 },
    serviceWorkers: 'block',
    reducedMotion: 'no-preference',
  })
  const errors = []
  page.on('pageerror', (err) => errors.push(err.message))
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.addInitScript(installSettingsBridge, 'ru')
  await page.goto(origin)
  await page.locator('aside').getByRole('button', { name: 'Настройки', exact: true }).click()
  const nav = page.locator('.prefsNav nav')
  const section = (name) => nav.getByRole('button', { name, exact: true })
  const lens = nav.locator('[data-glass-base]')
  await lens.waitFor()
  await page.evaluate(() => {
    // A React commit can take more than one microtask. On software renderers
    // an entire flight can also finish between frames and leave getAnimations().
    // Observe the actual WAAPI call on this pill without changing its playback.
    window.startSettingsFlight = async (pill, button) => {
      const animate = pill.animate
      let flight
      pill.animate = function (...args) {
        flight = animate.apply(this, args)
        return flight
      }
      try {
        button.click()
        await Promise.resolve()
        const deadline = performance.now() + 5000
        while (!flight && performance.now() < deadline) await new Promise(requestAnimationFrame)
        if (!flight) throw Error('No settings lens animation for ' + button.textContent)
        if (!button.hasAttribute('aria-current')) throw Error('Wrong settings selection for ' + button.textContent)
        return flight
      } finally {
        delete pill.animate
      }
    }
  })
  const motion = await nav.evaluate(async (root) => {
    const glass = root.querySelector('[data-glass-base]')
    const options = [...root.querySelectorAll('button')]
    const frames = []
    const flights = []
    const frame = () => new Promise(requestAnimationFrame)
    const position = () => {
      if (glass !== root.querySelector('[data-glass-base]')) throw Error('The active lens was replaced')
      return glass.getBoundingClientRect().top
    }
    for (const [to, reverseAfter] of [[5, 72], [0, 205], [2, Infinity]]) {
      const start = position()
      const animation = await window.startSettingsFlight(glass, options[to])
      const transforms = animation.effect.getKeyframes().map((key) => new DOMMatrix(key.transform))
      const times = []
      while (animation.playState === 'running') {
        times.push(await frame())
        // A slow first paint can precede the compositor's start time. Do not
        // reverse from an unchanged position, which would produce no flight.
        if (animation.currentTime >= reverseAfter && Math.abs(position() - start) > 1) break
      }
      for (let i = 1; i < times.length; i++) frames.push(times[i] - times[i - 1])
      flights.push({ start, end: position(), stretch: Math.max(...transforms.map((m) => m.d)) })
    }
    const settled = position()
    await new Promise((resolve) => setTimeout(resolve, 1050))
    const drift = Math.abs(position() - settled)
    const offset = Math.abs(position() - options[2].getBoundingClientRect().top)
    frames.sort((a, b) => a - b)
    return { flights, drift, offset, frames: frames.length, p95: frames[Math.floor(frames.length * 0.95)] }
  })
  assert.ok(motion.flights.every((f) => f.stretch > 1 && Math.abs(f.end - f.start) > 1), JSON.stringify(motion))
  assert.ok(motion.drift < 0.5 && motion.offset < 1, JSON.stringify(motion))
  console.log('PASS settings spring, reversals and one second after settling', motion)

  const stereo = page.locator('.prefBody details').filter({ hasText: 'Баланс и стерео' })
  const header = stereo.locator('summary')
  await header.press('Space')
  assert.ok(
    await header.evaluate((el) => el.matches(':focus-visible') && parseFloat(getComputedStyle(el).outlineWidth) > 0),
  )
  for (const width of [1180, 870, 390]) {
    await page.setViewportSize({ width, height: 800 })
    const gaps = await stereo.evaluate((el) => {
      if (el.scrollWidth > el.clientWidth + 1) throw Error('Stereo controls overflow')
      const boxes = [...el.querySelectorAll(':scope > .field')].map((row) => row.getBoundingClientRect())
      return boxes.slice(1).map((box, i) => box.top - boxes[i].bottom)
    })
    assert.ok(gaps.length === 2 && gaps.every((gap) => gap >= 8), JSON.stringify({ width, gaps }))
  }
  await header.press('Enter')
  assert.equal(await stereo.evaluate((el) => el.open), false)
  await page.setViewportSize({ width: 1180, height: 800 })
  const filter = page.locator('.prefsNav input')
  await filter.fill('неттакойнастройки')
  await lens.waitFor({ state: 'hidden' })
  await filter.fill('эквалайзер')
  await lens.waitFor()
  await filter.clear()
  await page.waitForFunction(() => {
    const y = (target) => document.querySelector('.prefsNav nav ' + target).getBoundingClientRect().y
    return Math.abs(y('[data-glass-base]') - y('[aria-current]')) < 1
  })
  const active = await section('Эквалайзер').boundingBox()
  const target = await section('Звук').boundingBox()
  await page.mouse.move(active.x + 14, active.y + active.height / 2)
  await page.mouse.down()
  await page.mouse.move(target.x + 14, target.y + target.height / 2, { steps: 6 })
  await page.mouse.up()
  await section('Звук').locator('[data-glass-highlight]').waitFor()
  await page.waitForFunction(() => !document.querySelector('.settingsTabs[data-glass-moving]'))
  await section('Хранилище').click()
  await page.setViewportSize({ width: 390, height: 815 })
  await page.waitForFunction(() => {
    const root = document.querySelector('.settingsTabs[data-glass-rail]')
    if (!root || root.scrollLeft === 0) return false
    const selected = root.querySelector('[aria-current]').getBoundingClientRect()
    const glass = root.querySelector('[data-glass-base]').getBoundingClientRect()
    return selected.right <= root.getBoundingClientRect().right + 1 && Math.abs(glass.x - selected.x) < 1
  })
  const horizontal = await nav.evaluate(async (root) => {
    const pill = root.querySelector('[data-glass-base]')
    const before = pill.getBoundingClientRect()
    const next = root.querySelector('[aria-current]').previousElementSibling
    const animation = await window.startSettingsFlight(pill, next)
    const first = new DOMMatrix(animation.effect.getKeyframes()[0].transform)
    await animation.finished
    const after = pill.getBoundingClientRect()
    return {
      widthJump: Math.abs(first.a * after.width - before.width),
      offset: Math.abs(after.x - next.getBoundingClientRect().x),
    }
  })
  assert.ok(horizontal.widthJump < 1 && horizontal.offset < 1, JSON.stringify(horizontal))
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await lens.waitFor({ state: 'detached' })
  await section('Эффекты').click()
  await section('Эффекты').locator('[data-glass-highlight]').waitFor()
  assert.deepEqual(errors, [])
  console.log('PASS settings row spacing, keyboard focus, narrow layout, search, pointer drag and reduced motion')
} finally {
  await browser.close()
}
