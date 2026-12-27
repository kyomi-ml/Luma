// Run against the built dist. The fixture uses silent audio and a fresh in-memory profile.
import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'
import { armDegrees } from '../src/turntable.mjs'

function bridge() {
  const language = location.search.slice(1)
  const art = location.origin + '/icon.png'
  const queue = [art, null, 'data:image/png;base64,eg==', art].map((cover, i) => ({
    id: String(i + 1),
    title: 'After dark ' + (i + 1),
    artist: 'Noon',
    seconds: 33,
    cover,
  }))
  const state = (window.fixture = {
    volume: 0,
    queue,
    position: 0,
    files: [],
    settings: {
      language,
      sounds: false,
      updates: false,
      originals: false,
      tray: false,
      autoplay: false,
      silver: 'graphite',
      glass: 41,
      privateMode: true,
      ...JSON.parse(sessionStorage.settings || '{}'),
    },
  })
  window.windowCalls = []
  let fullscreen = false
  let emit
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => fullscreen, startDragging() {} }) },
    event: {
      listen(_, callback) {
        emit = callback
      },
    },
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
            Object.assign(state, structuredClone(args[0].value))
            sessionStorage.settings = JSON.stringify(state.settings)
            return
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'chart':
            return []
          case 'device':
            return { id: '', name: 'Test' }
          case 'window':
            window.windowCalls.push(args[0])
            if (/fullscreen/i.test(args[0])) {
              fullscreen = args[0] === 'toggleFullscreen' ? !fullscreen : args[0] === 'fullscreen'
              emit({ payload: { event: 'fullscreen', data: fullscreen } })
            }
            return
          case 'stream':
            return { url: location.origin + '/fixture.wav', tag: 'Wave' }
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
  args: ['--mute-audio', '--disable-background-networking'],
})
try {
  const page = await browser.newPage({ viewport: { width: 1330, height: 875 }, serviceWorkers: 'block' })
  page.setDefaultTimeout(7500)
  const errors = []
  page.on('pageerror', (e) => errors.push(e.message))
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.addInitScript(bridge)
  const room = page.locator('.room')
  const deck = room.locator('.turntable')
  const platter = deck.locator('.discPlatter')
  const label = deck.locator('.discLabel')
  const options = room.locator('.vinylOptions')
  const button = (parent, name) => parent.getByRole('button', { name, exact: true })
  const radio = (parent, name) => parent.getByRole('radio', { name, exact: true })
  const rotation = () => label.evaluate((el) => getComputedStyle(el).transform)
  const snapshot = async (name) => {
    if (process.env.VINYL_SHOTS) await page.screenshot({ path: '.cache/vinyl-' + name + '.png' })
  }
  const coverLoaded = () =>
    page.waitForFunction(() => document.querySelector('.discLabel img')?.naturalWidth > 0)
  const visible = () =>
    page.waitForFunction(
      () =>
        ['.roomBar', '.vinylOptions'].every(
          (s) => getComputedStyle(document.querySelector(s)).opacity === '1',
        ) && document.elementFromPoint(innerWidth / 2, innerHeight - 55)?.closest('footer') !== null,
    )
  const hidden = () =>
    page.waitForFunction(
      () =>
        ['.roomBar', '.vinylOptions'].every(
          (s) => getComputedStyle(document.querySelector(s)).opacity === '0',
        ) && document.elementFromPoint(innerWidth / 2, innerHeight - 55)?.closest('.room') !== null,
    )
  const assertFits = async () => {
    const rects = await room.evaluate((el) =>
      ['.roomBar', '.discPlatter', 'h1', '.vinylOptions', 'footer'].map((s) =>
        (s === 'footer' ? document.querySelector(s) : el.querySelector(s)).getBoundingClientRect().toJSON(),
      ),
    )
    const [bar, disc, title, controls, footer] = rects
    assert.ok(
      bar.bottom <= disc.top &&
        disc.bottom <= title.top &&
        title.bottom <= controls.top &&
        controls.bottom < footer.top,
      JSON.stringify(rects),
    )
    assert.ok(Math.abs(disc.width - disc.height) < 1 && disc.width >= 160)
    assert.ok(
      await room.evaluate((el) =>
        [...el.querySelectorAll('button,[role=radio]')].every((b) => {
          const r = b.getBoundingClientRect()
          return r.left >= 0 && r.right <= innerWidth
        }),
      ),
      'Every control is on screen',
    )
  }
  await page.goto(origin + '/?ru')
  await page.locator('footer .title').click()
  await radio(room, 'Винил').click()
  await coverLoaded()
  assert.equal(await platter.getAttribute('data-finish'), 'black')
  const artwork = button(options, 'Обложка на этикетке')
  assert.equal(await artwork.getAttribute('aria-pressed'), 'true')
  await assertFits()
  await page.waitForTimeout(800)
  await snapshot('black')
  const finish = () => platter.evaluate((el) => getComputedStyle(el).backgroundImage)
  const initial = await finish()
  await radio(options, 'Графит').click()
  const graphite = await finish()
  await page.keyboard.press('ArrowRight')
  await deck.locator('[data-finish=silver]').waitFor()
  assert.equal(new Set([initial, graphite, await finish()]).size, 3)
  await artwork.click()
  assert.equal(await label.locator('img').count(), 0)
  assert.equal(await artwork.getAttribute('aria-pressed'), 'false')
  await page.waitForFunction(() => window.fixture.settings.vinylArtwork === false)
  await page.waitForTimeout(500)
  await snapshot('silver')
  await page.reload()
  await page.locator('footer .title').click()
  await deck.locator('[data-finish=silver]').waitFor()
  assert.equal(await artwork.getAttribute('aria-pressed'), 'false')
  assert.deepEqual(
    await page.evaluate(() => {
      const s = window.fixture.settings
      return [s.silver, s.glass, s.privateMode]
    }),
    ['graphite', 41, true],
  )
  await artwork.click()
  await coverLoaded()
  console.log('PASS three finishes, artwork preference, reload, other settings retained')
  await deck.press('Enter')
  await room.locator('.turntable[data-spin=on]').waitFor()
  const moving = await rotation()
  await page.waitForTimeout(145)
  assert.notEqual(await rotation(), moving)
  await deck.click()
  await room.locator('.turntable[data-spin=off]').waitFor()
  await page.waitForTimeout(100)
  const paused = await rotation()
  await page.waitForTimeout(165)
  assert.equal(await rotation(), paused)
  const seek = page.locator('footer input[aria-label="Позиция"]')
  await seek.fill('22')
  await page.waitForFunction(() => document.querySelector('.waveSeek input').valueAsNumber === 22)
  const angle = await deck.locator('.deckArm').evaluate((el) => parseFloat(el.style.transform.slice(7)))
  assert.ok(Math.abs(angle - armDegrees(22, 33)) < 0.01)
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await deck.press('Enter')
  await page.locator('footer .mainPlay[aria-label="Пауза"]').waitFor()
  assert.equal(await rotation(), 'none')
  assert.equal(await deck.getAttribute('data-spin'), 'off')
  for (const n of [2, 3, 4]) {
    await button(page.locator('footer'), 'Следующий').click()
    await room.getByRole('heading', { name: 'After dark ' + n }).waitFor()
    if (n === 4) await coverLoaded()
    else {
      await label.locator('img').waitFor({ state: 'detached' })
      assert.ok(await label.locator('.vinylStamp').isVisible())
      assert.equal(await label.locator('.cover:visible').count(), 0)
    }
  }
  console.log(
    'PASS Enter, pause, rotation, seek, reduced motion and changing artwork with missing or broken images',
  )
  await button(room, 'На весь экран').click()
  await room.locator('.roomBar').waitFor()
  await hidden()
  await snapshot('idle')
  const back = button(room, 'Вернуться к списку')
  assert.ok(await back.isVisible())
  await page.mouse.move(400, 370)
  await visible()
  await page.keyboard.press('Tab')
  await page.waitForTimeout(3100)
  assert.equal(await room.getAttribute('data-idle'), null, 'Keyboard focus must remain visible')
  await visible()
  await button(room, 'Выйти из полного экрана').click()
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await page.keyboard.press('F11')
  await room.locator('.roomBar').waitFor()
  await page.mouse.click(400, 370)
  await hidden()
  await page.keyboard.press('Escape')
  await room.waitFor({ state: 'detached' })
  assert.deepEqual(await page.evaluate(() => window.windowCalls.filter((s) => /fullscreen/i.test(s))), [
    'fullscreen',
    'exitFullscreen',
    'toggleFullscreen',
    'exitFullscreen',
  ])
  console.log('PASS idle controls, mouse wake, persistent keyboard focus, exit and Escape')
  await page.evaluate(() => sessionStorage.clear())
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(origin + '/?en')
  await page.locator('footer .title').click()
  await radio(room, 'Vinyl').click()
  await radio(options, 'Silver').click()
  await button(options, 'Artwork on the label').click()
  await page.waitForTimeout(900)
  await snapshot('narrow')
  await assertFits()
  assert.doesNotMatch(await room.innerText(), /[а-яё]/i)
  await page.setViewportSize({ width: 870, height: 600 })
  await page.waitForTimeout(900)
  await snapshot('compact')
  await assertFits()
  assert.deepEqual(errors, [])
  console.log('PASS RU + EN, desktop, compact and narrow layout')
} finally {
  await browser.close()
}
