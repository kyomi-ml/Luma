import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { resolve } from 'node:path'
import { origin, serve } from './web-audio-fixture.mjs'
import { eqPlan } from '../src/dsp.mjs'
import { responseAt } from '../src/peq.mjs'

// A unit impulse in OfflineAudioContext tests the actual browser biquads and
// their A/B switch. No samples are sent to any playback device.
async function measure(page, rate) {
  const eq = {
    gains: Array(12).fill(0),
    bands: 12,
    auto: true,
    peq: [
      { hz: 160, db: 5.5, q: 1.5 },
      { hz: 2600, db: -3.2, q: 0.8 },
    ],
  }
  const plan = eqPlan(eq, rate)
  const bypass = eqPlan({ ...eq, peqBypass: true }, rate)
  const points = [40, 160, 300, 1000, 2600, 6500, 15000]
  const results = await page.evaluate(
    async ({ rate, points, eq, plan, bypass }) => {
      const { equalizerStage } = await import('/peq.mjs')
      const ctx = new OfflineAudioContext(1, rate * 2, rate)
      const source = ctx.createBufferSource()
      const buffer = ctx.createBuffer(1, rate * 2, rate)
      for (const second of [0, 1]) buffer.getChannelData(0)[second * rate] = 1
      source.buffer = buffer
      const stage = equalizerStage(ctx, source, eq, plan, Array(12).fill(1000))
      stage.output.connect(ctx.destination)
      source.start()
      const updating = ctx.suspend(0.5).then(async () => {
        const reused = stage.update({ ...eq, peqBypass: true }, bypass)
        await ctx.resume()
        return reused
      })
      const pcm = (await ctx.startRendering()).getChannelData(0)
      function db(hz, offset) {
        let x = 0,
          y = 0
        for (let i = 0; i < rate / 3; i++) {
          const w = (2 * Math.PI * hz * i) / rate
          x += pcm[i + offset] * Math.cos(w)
          y += pcm[i + offset] * Math.sin(w)
        }
        return 10 * Math.log10(x * x + y * y)
      }
      return { reused: await updating, values: points.map((hz) => [hz, db(hz, 0), db(hz, rate)]) }
    },
    { rate, points, eq, plan, bypass },
  )
  assert(results.reused)
  for (const [hz, normal, flat] of results.values) {
    const expected = responseAt(plan.peq, rate, hz) + plan.preamp
    assert(Math.abs(normal - expected) < 0.025, `${rate} Hz, ${hz} Hz, actual ${normal} expected ${expected}`)
    assert(Math.abs(flat - plan.preamp) < 0.025, 'A/B bypass must be flat at the same preamp')
  }
  console.log('PASS OfflineAudioContext, PEQ response and bypass at', rate, 'Hz')
}

function installBridge() {
  const state = JSON.parse(sessionStorage.getItem('testProfile') || 'null') || {
    settings: {
      language: location.search === '?en' ? 'en' : 'ru',
      sounds: false,
      updates: false,
      originals: false,
    },
    files: [{ id: 'local-one', file: 'one', title: 'Fixture', artist: 'Test', seconds: 10 }],
  }
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen() {} },
    core: {
      async invoke(method, { name, args }) {
        switch (name) {
          case 'init':
            return location.origin + '/'
          case 'profileOpen':
            return { epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [] }
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite':
            Object.assign(state, args[0].value)
            sessionStorage.setItem('testProfile', JSON.stringify(state))
            return
          case 'chart':
            return []
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'device':
            return { id: 'sample', name: 'Mock' }
          case 'cloud':
            return { connected: false, cached: [], local: [] }
          default:
            return null
        }
      },
    },
  }
}

async function checkControls(page, locale) {
  const en = locale === 'en'
  const button = (parent, name) => parent.getByRole('button', { name, exact: true })
  const panel = page.locator('.parametricEQ')
  const add = button(panel, en ? 'Add band' : 'Добавить полосу')
  const fields = panel.getByRole('textbox')
  const read = () => page.evaluate(async () => (await window.music.call('storageRead')).eq)
  // React commits the control before saved() queues the profile write. Wait
  // for the specific persisted value, not just any storageWrite or UI frame.
  async function saved(path, expected) {
    await page.waitForFunction(
      ({ path, expected }) => {
        const eq = JSON.parse(sessionStorage.getItem('testProfile'))?.eq
        return path.split('.').reduce((value, key) => value?.[key], eq) === expected
      },
      { path, expected },
    )
    return read()
  }
  const bands = panel.locator('.peqBands [aria-pressed]')
  async function checkFocus(nth) {
    const active = bands.nth(nth - 1)
    assert.equal(await active.getAttribute('aria-pressed'), 'true')
    assert(await active.evaluate((band) => band === document.activeElement), 'Focus on band ' + nth)
  }
  async function addBand(nth) {
    await add.click()
    await checkFocus(nth)
  }
  async function open() {
    await page.goto(origin + '/?' + locale)
    await page.locator('.homeView').waitFor()
    await button(page.locator('aside'), en ? 'Settings' : 'Настройки').click()
    await button(page.locator('.prefsNav nav'), en ? 'Equalizer' : 'Эквалайзер').click()
    await panel.locator('summary').click()
  }
  await page.evaluate(() => sessionStorage.clear())
  await open()
  await addBand(1)
  const frequency = panel.getByRole('slider').first()
  assert.equal(await frequency.inputValue(), '1000')
  assert.equal((await saved('peq.0.hz', 1000)).peq[0].hz, 1000)
  await frequency.press('ArrowRight')
  await panel.locator('.peqControl input[type=range][aria-valuetext^="1001 "]').waitFor()
  assert.equal(await frequency.inputValue(), '1001')
  assert.equal(await fields.first().inputValue(), '1001')
  assert.equal((await saved('peq.0.hz', 1001)).peq[0].hz, 1001)
  const enter = async (nth, text) => {
    const field = fields.nth(nth)
    await field.fill(text)
    await field.press('Enter')
  }
  await enter(0, '160')
  await enter(1, en ? '5.5' : '5,5')
  await enter(2, '1.5')
  assert.deepEqual((await saved('peq.0.q', 1.5)).peq[0], { hz: 160, db: 5.5, q: 1.5 })
  await page.getByRole('switch', { name: en ? 'Automatic preamp' : 'Автоматическое предусиление' }).click()
  assert.equal((await saved('auto', false)).auto, false)
  await panel.getByRole('status').getByRole('button').click()
  assert.equal((await saved('auto', true)).auto, true)
  await enter(1, '13')
  assert.equal(await fields.nth(1).getAttribute('aria-invalid'), 'true')
  await fields.nth(1).press('Escape')
  assert.equal((await read()).peq[0].db, 5.5)
  await addBand(2)
  await enter(0, '2600')
  await enter(1, '-3.2')
  assert.equal((await saved('peq.1.db', -3.2)).peq[1].hz, 2600)
  const curve = panel.getByRole('img')
  await curve.waitFor()
  assert.match(await curve.getAttribute('aria-label'), /PEQ/)
  if (en) assert.doesNotMatch(await panel.innerText(), /[А-Яа-яЁё]/)
  const band = panel.getByRole('switch')
  await band.click()
  assert.equal((await saved('peq.1.enabled', false)).peq[1].enabled, false)
  await button(panel, en ? 'Bypass PEQ' : 'Без PEQ').click()
  assert.equal((await saved('peqBypass', true)).peqBypass, true)
  await open()
  assert.equal((await read()).peq[1].enabled, false)
  await button(panel, en ? 'Apply PEQ' : 'Вернуть PEQ').click()
  assert.equal((await saved('peqBypass', false)).peqBypass, false)
  // Hold the next frame until a real click reaches the new slider. A deferred
  // focus() from the add handler must not take it back from the user.
  await add.evaluate((button) => button.scrollIntoView({ block: 'center', behavior: 'instant' }))
  await page.clock.pauseAt(await page.evaluate(() => Date.now() + 5000))
  await add.click()
  await checkFocus(3)
  await frequency.click()
  await page.clock.runFor(64)
  assert(await frequency.evaluate((slider) => slider === document.activeElement))
  await page.clock.resume()
  for (let i = 4; i <= 6; i++) await addBand(i)
  assert.equal((await saved('peq.length', 6)).peq.length, 6)
  assert.equal(await add.count(), 0)
  for (const width of [1120, 900, 390, 320]) {
    await page.setViewportSize({ width, height: 840 })
    await panel.scrollIntoViewIfNeeded()
    assert(
      await panel.evaluate((element) => element.scrollWidth <= element.clientWidth + 1),
      'Overflow at ' + width,
    )
  }
  await page.setViewportSize({ width: 1120, height: 840 })
  await button(panel, en ? 'Remove band 6' : 'Убрать полосу 6').click()
  await checkFocus(5)
  assert.equal((await saved('peq.length', 5)).peq.length, 5)
  await button(page.locator('.prefBody'), en ? 'Reset' : 'Сбросить').click()
  await page.waitForFunction(() => {
    const eq = JSON.parse(sessionStorage.getItem('testProfile'))?.eq
    return eq?.gains?.every((gain) => gain === 0) && !eq.peq?.length
  })
  console.log(
    'PASS',
    locale,
    'precise PEQ, keyboard, invalid input, A/B, per-band mute, restart and narrow layouts',
  )
}

const browser = await chromium.launch({
  ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
  headless: true,
  args: ['--mute-audio', '--disable-background-networking'],
})
try {
  const page = await browser.newPage({ viewport: { width: 1120, height: 840 }, serviceWorkers: 'block' })
  page.setDefaultTimeout(12000)
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.route(origin + '/blank', (route) =>
    route.fulfill({ contentType: 'text/html', body: '<!doctype html>' }),
  )
  await page.route(origin + '/peq.mjs', (route) =>
    route.fulfill({
      path: resolve(import.meta.dirname, '../src/peq.mjs'),
      contentType: 'text/javascript',
    }),
  )
  await page.goto(origin + '/blank')
  for (const rate of [32000, 44100, 48000, 96000]) await measure(page, rate)
  await page.addInitScript(installBridge)
  await page.clock.install()
  for (const language of ['ru', 'en']) await checkControls(page, language)
  assert.deepEqual(errors, [])
} finally {
  await browser.close()
}
