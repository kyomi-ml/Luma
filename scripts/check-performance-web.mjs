import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { graphicsTestArgs } from './graphics-test-options.mjs'
import { origin, serve } from './web-audio-fixture.mjs'

function bridge(language) {
  const account = { uid: '123', name: 'PrivateName' }
  const cover = location.origin + '/covers/player.svg'
  const state = {
    settings: { language, updates: false, tint: false },
    volume: 0,
    queue: [{ id: '21', title: 'PrivateTitle', artist: 'PrivateArtist', seconds: 33, cover }],
    position: 0,
    lists: Array.from({ length: 48 }, (_, i) => ({
      id: 'p' + i, title: 'List ' + i, tracks: [], cover: location.origin + '/covers/' + i + '.svg',
    })),
  }
  window.fixture = {
    state, windows: [], posts: 0, hint: { fullscreen: false, battery: false }, hintCount: 0, memoryCount: 0,
    memory: { browserBytes: 4194304, rendererBytes: 10485760, gpuProcessBytes: null, token: 'PrivateToken' },
  }
  const post = Worker.prototype.postMessage
  Worker.prototype.postMessage = function (data, ...rest) {
    if (typeof data?.x === 'number') window.fixture.posts++
    return post.call(this, data, ...rest)
  }
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen(_, cb) { window.fixture.emit = (event, data) => cb({ payload: { event, data } }) } },
    core: {
      async invoke(_, { name, args }) {
        switch (name) {
          case 'init': return location.origin + '/'
          case 'profileOpen':
            return { epoch: 1, name: 'PrivateProfile', unowned: [], groups: {}, shared: [], people: [], account }
          case 'account': return account
          case 'storageRead': return structuredClone(state)
          case 'storageWrite': Object.assign(state, args[0].value); return
          case 'playlists': return { items: [] }
          case 'favorites':
          case 'chart': return []
          case 'versions': return { tracks: {}, albums: {}, count: 0 }
          case 'device': return { id: 'test', name: 'PrivateDevice' }
          case 'window':
            window.fixture.windows.push(args)
            await new Promise(resolve => setTimeout(resolve, 8))
            return true
          case 'resourceHint':
            window.fixture.hintCount++
            return structuredClone(window.fixture.hint)
          case 'rendererMemory':
            window.fixture.memoryCount++
            if (!window.fixture.memory) throw Error('PrivateError')
            return structuredClone(window.fixture.memory)
          case 'saveDocument':
            window.fixture.saved = structuredClone(args[0])
            return true
          default: return null
        }
      },
    },
  }
}

async function motion(page) {
  await page.waitForFunction(() => {
    const canvas = document.querySelector('.fabric canvas')
    return canvas && !canvas.hidden && !canvas.style.visibility && canvas.width !== 300
  })
  return page.evaluate(async () => {
    const start = window.fixture.posts
    const frames = []
    let previous = await new Promise(requestAnimationFrame)
    for (let frame = 0; frame < 12; frame++) {
      for (let j = 0; j < 20; j++) window.dispatchEvent(new PointerEvent('pointermove', {
        clientX: j * 12 + frame, clientY: 210 + j, pointerType: 'mouse',
      }))
      const now = await new Promise(requestAnimationFrame)
      frames.push(now - previous)
      previous = now
    }
    await new Promise(requestAnimationFrame)
    frames.sort((a, b) => a - b)
    return { posts: window.fixture.posts - start, p50: +frames[5].toFixed(1), max: +frames.at(-1).toFixed(1) }
  })
}

async function check(browser, language) {
  const page = await browser.newPage({ viewport: { width: 1060, height: 768 }, serviceWorkers: 'block' })
  const errors = [], covers = []
  page.on('pageerror', (error) => errors.push(error.message))
  page.setDefaultTimeout(13500)
  await page.route('**/*', (route) => {
    const url = new URL(route.request().url())
    if (url.origin === origin && url.pathname.startsWith('/covers/')) {
      covers.push(url.pathname.slice(8))
      return route.fulfill({
        contentType: 'image/svg+xml',
        body: '<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><rect width="100" height="100" fill="#ddd"/></svg>',
      })
    }
    return serve(route)
  })
  await page.routeWebSocket('**/*', socket => socket.close())
  await page.addInitScript(bridge, language)
  await page.goto(origin)
  await page.locator('footer .currentTrack img').waitFor()
  const activity = await motion(page)
  console.log(language, 'worker pointer updates for 240 events in 12 frames', activity, 'covers', covers.slice(0, 4), covers.length)

  assert.equal(covers[0], 'player.svg')
  assert.ok(covers.length > 1 && covers.length < 25)
  assert.ok(activity.posts > 0 && activity.posts <= 12, 'visible worker should receive up to one pointer update per refresh')
  assert.deepEqual(await page.evaluate(() => [window.fixture.hintCount, window.fixture.memoryCount]), [0, 0])
  const say = (ru, en) => language === 'ru' ? ru : en
  const side = (ru, en) => page.locator('aside').getByRole('button', { name: say(ru, en), exact: true })
  const press = (ru, en) => page.locator('.prefBody').getByRole('button', { name: say(ru, en), exact: true })
  const toggle = (ru, en) => page.getByRole('switch', { name: say(ru, en), exact: true })
  const open = async (ru, en) => {
    const name = say(ru, en)
    await page.locator('.perfTools summary').filter({ hasText: name }).first().click()
  }
  async function eco(expected) {
    await page.waitForFunction(value => document.querySelector('.shell').hasAttribute('data-eco') === value, expected)
  }
  const settings = () => side('Настройки', 'Settings').click()
  const perf = () => side('Производительность', 'Performance').click()
  const look = () => side('Интерфейс', 'Interface').click()
  await settings()
  await perf()
  await eco(false)
  await press('Попробовать на 10 секунд', 'Try for 10 seconds').click()
  await eco(true)
  if (language === 'ru') await eco(false)
  else {
    await press('Завершить просмотр', 'Stop preview').click()
    await eco(false)
  }
  assert.notEqual(await page.evaluate(() => window.fixture.state.settings.eco), true)
  await open('Автоматическая экономия', 'Automatic power saving')
  await page.evaluate(() => { window.fixture.hint.battery = true })
  await toggle('При работе от батареи', 'On battery power').click()
  await eco(true)
  await toggle('При работе от батареи', 'On battery power').click()
  await eco(false)
  await page.evaluate(() => { window.fixture.hint = { battery: false, fullscreen: true } })
  await toggle('Когда другое приложение на весь экран', 'When another app is full-screen').click()
  await eco(true)
  await page.evaluate(() => {
    window.fixture.hint = null
    window.dispatchEvent(new Event('focus'))
  })
  await eco(false)
  await page.locator('.perfTools [role="status"]').waitFor()
  await toggle('Когда другое приложение на весь экран', 'When another app is full-screen').click()
  await open('Время запуска', 'Startup time')
  await press('Запомнить запуск', 'Save baseline').click()
  await page.waitForFunction(() => window.fixture.state.settings.performanceReference?.firstFrame)
  await open('Память и обложки', 'Memory and covers')
  await page.locator('.perfTools').getByText(/^10 (МиБ|MiB)$/).waitFor()
  await page.evaluate(() => { window.fixture.memory = null })
  await press('Измерить снова', 'Measure again').click()
  await page.waitForFunction(() => document.querySelectorAll('.perfTools td').length > 12)
  await page.evaluate(() => { window.fixture.memory = { rendererBytes: 1234, path: 'PrivatePath', gpuProcessBytes: -1 } })
  await open('Плавность и ввод', 'Frame pacing and input')
  await press('Начать замер', 'Start recording').click()
  await look()
  await toggle('Движение фона', 'Background motion').click()
  await page.locator('.fabric canvas').waitFor({ state: 'detached' })
  assert.equal(await page.locator('.shell[data-still]').count(), 0)
  // The recorder must keep sampling while decorative motion is disabled.
  // Do not assume that a fixed number of clicks yields 30 rendered frames.
  await page.evaluate(async () => {
    for (let frame = 0; frame < 36; frame++) await new Promise(requestAnimationFrame)
  })
  await toggle('Движение фона', 'Background motion').click()
  await page.locator('.fabric canvas').waitFor({ state: 'attached' })
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.locator('.shell[data-still]').waitFor()
  await page.locator('.fabric canvas').waitFor({ state: 'detached' })
  await page.locator('.windowBtns .expand').click()
  assert.equal(await page.evaluate(() => window.fixture.windows.at(-1)[1]), false)
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await page.locator('.fabric canvas').waitFor({ state: 'attached' })
  const choice = page.locator('select.noctChoice').first()
  await choice.focus()
  for (let i = 0; i < 3; i++) {
    await choice.press('Alt+ArrowDown')
    await choice.press('Escape')
  }
  await page.locator('.prefsBack').click()
  await page.locator('.libraryTabs').waitFor()
  const reversal = await page.evaluate(async () => {
    const root = document.querySelector('.libraryTabs')
    const options = root.querySelectorAll('[role=radio], [role=tab]')
    const nextFrame = () => new Promise(resolve => requestAnimationFrame(resolve))
    const moving = () => root.hasAttribute('data-glass-moving') || root.hasAttribute('data-glass-traveling')
    const frozenWindow = () => document.documentElement.hasAttribute('data-window-zoom')
    const now = () => root.querySelector('[data-glass-highlight]')?.getBoundingClientRect().y
    const lens = () => root.querySelector('[data-glass-base]')?.getBoundingClientRect().y
    await nextFrame()
    await nextFrame()
    const initial = now()
    const initialLens = lens()
    for (const index of [2, 0, 3, 0]) {
      options[index].click()
      await new Promise(resolve => setTimeout(resolve, 45))
    }
    const expand = document.querySelector('.windowBtns .expand')
    expand.click()
    expand.click()
    window.fixture.emit('window-suspended', true)
    await new Promise(resolve => setTimeout(resolve, 150))
    const frozen = document.documentElement.hasAttribute('data-window-zoom')
    window.fixture.emit('window-suspended', false)
    // The animation's finish notification and resize work are delivered on
    // rendered frames. A software GPU can take longer than the animation's
    // duration to render a single frame, even when timers continue to run.
    const restored = performance.now()
    const observe = async () => {
      if (performance.now() - restored > 9000) throw Error('Rail did not settle after resume')
      await nextFrame()
    }
    await observe()
    await observe()
    while (moving() || frozenWindow()) await observe()
    const end = now()
    const endLens = lens()
    const settledAt = performance.now()
    let observed = 0
    do {
      await nextFrame()
      observed++
      if (now() !== end || lens() !== endLens || moving() || frozenWindow())
        throw Error('Sidebar changed in the second after settling')
    } while (performance.now() - settledAt < 1010 || observed < 2)
    return {
      initial, end, settled: now(), initialLens, endLens, observed, frozen, paused: document.documentElement.hasAttribute('data-window-zoom'),
      selected: options[0].getAttribute('aria-checked') === 'true' || options[0].getAttribute('aria-selected') === 'true',
      moving: root.hasAttribute('data-glass-moving') || root.hasAttribute('data-glass-traveling'),
    }
  })
  assert.equal(reversal.frozen, true)
  assert.equal(reversal.paused, false)
  assert.equal(reversal.selected, true)
  assert.equal(reversal.moving, false)
  assert.ok(Number.isFinite(reversal.initial) && Math.abs(reversal.initial - reversal.end) < 1)
  assert.equal(reversal.end, reversal.settled)
  assert.ok(Number.isFinite(reversal.initialLens) && Math.abs(reversal.initialLens - reversal.endLens) < 0.51)
  assert.ok(reversal.observed >= 2)
  await settings()
  await perf()
  await press('Завершить замер', 'Stop recording').click()
  assert.equal(await page.locator('.perfReview pre').isVisible(), false)
  await page.locator('.perfReview summary').click()
  const raw = await page.locator('.perfReview pre').innerText()
  assert.doesNotMatch(raw, /Private|token|path|https?|svg|profileId|uid|localhost/i)
  assert.ok(raw.length < 65536)
  const report = JSON.parse(raw)
  assert.equal(report.memory.rendererBytes, 1234)
  assert.equal(report.memory.gpuProcessBytes, null)
  assert.ok(report.framesMs.count > 30, 'Recorded ' + report.framesMs.count + ' frame intervals')
  assert.ok(report.inputMs.count > 4, 'Recorded ' + report.inputMs.count + ' input events')
  assert.ok(report.framesMs.p99 >= report.framesMs.p95 && report.inputMs.p95 >= report.inputMs.p50)
  assert.equal(report.referenceMs.firstFrame, report.startupMs.firstFrame)
  assert.equal(await page.evaluate(() => window.fixture.saved), undefined)
  await press('Сохранить JSON', 'Save JSON').click()
  assert.deepEqual(await page.evaluate(() => window.fixture.saved), { kind: 'diagnostics', text: raw })
  console.log(language, 'capture', report.framesMs, report.inputMs, 'retained covers', report.covers.retainedCount)
  await page.setViewportSize({ width: 320, height: 840 })
  await page.waitForTimeout(150)
  assert.deepEqual(await page.locator('.perfTools[open] > div').evaluateAll(nodes => nodes
    .filter(node => node.scrollWidth > node.clientWidth + 2).map(node => node.scrollWidth - node.clientWidth)), [])
  await press('Удалить замер', 'Discard recording').click()
  await press('Начать замер', 'Start recording').waitFor()
  assert.equal(await page.locator('.perfReview').count(), 0)
  console.log('PASS', language, 'eco preview, diagnostics, reduced motion, mocked suspension and rapid tab reversals')

  assert.deepEqual(errors, [])
  await page.close()
}
// Deliver the wider cover observer first, as Chromium can do on a cold start.
// The player cover is independent. Neighbours must wait for the viewport pass.
async function checkCoverOrder(browser) {
  const page = await browser.newPage({ viewport: { width: 1060, height: 768 }, serviceWorkers: 'block' })
  const covers = []
  await page.route('**/*', (route) => {
    const url = new URL(route.request().url())
    if (url.origin !== origin || !url.pathname.startsWith('/covers/')) return serve(route)
    covers.push(url.pathname.slice(8))
    return route.fulfill({
      contentType: 'image/svg+xml',
      body: '<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"/>',
    })
  })
  await page.routeWebSocket('**/*', socket => socket.close())
  await page.addInitScript(bridge, 'en')
  await page.addInitScript(() => {
    const pending = []
    let hold = true
    window.releaseViewport = () => {
      hold = false
      pending.splice(0).forEach(run => run())
    }
    window.IntersectionObserver = class extends IntersectionObserver {
      constructor(callback, options) {
        super((entries, observer) => {
          const cover = entries.some(entry => entry.target.matches('.cover') && entry.isIntersecting)
          if (cover && options?.rootMargin) window.nearbyReady = true
          if (cover && !options?.rootMargin && hold) pending.push(() => callback(entries, observer))
          else callback(entries, observer)
        }, options)
      }
    }
  })
  try {
    await page.goto(origin)
    await page.locator('footer .currentTrack img').waitFor()
    await page.waitForFunction(() => window.nearbyReady)
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))))
    assert.deepEqual([...new Set(covers)], ['player.svg'])
    await page.evaluate(() => window.releaseViewport())
    await page.locator('main .cover img').first().waitFor()
    assert.ok(covers.some(name => name !== 'player.svg'))
    console.log('PASS neighbourhood-first cover delivery waits for visible priorities')
  } finally {
    await page.close()
  }
}

const browser = await chromium.launch({
  ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
  headless: true,
  args: graphicsTestArgs,
})
try {
  for (const language of ['ru', 'en']) await check(browser, language)
  await checkCoverOrder(browser)
} finally {
  await browser.close()
}
