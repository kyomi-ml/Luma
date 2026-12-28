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
  window.setMinimized = (data) => emit({ payload: { event: 'window-suspended', data } })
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
          case 'lyrics':
            return Array.from({ length: 33 }, (_, i) => '[00:' + i + '.00]Sample ' + i).join('\n')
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
  await room.waitFor()
  assert.deepEqual(await room.locator('.roomBar [role="radio"]').allTextContents(), ['Обложка', 'Винил', 'Текст'])
  await radio(room, 'Винил').click()
  await coverLoaded()
  assert.equal(await platter.getAttribute('data-finish'), 'black')
  const artwork = button(options, 'Обложка на этикетке')
  assert.equal(await artwork.getAttribute('aria-pressed'), 'true')
  await assertFits()
  await page.waitForTimeout(800)
  await snapshot('black')
  const finish = () => platter.evaluate(async (el) => {
    const url = getComputedStyle(el).backgroundImage.match(/^url\("(.+)"\)$/)?.[1]
    if (!url) throw new Error('Missing vinyl texture')
    const disc = new Image()
    disc.src = url
    await disc.decode()
    if (disc.width < 512 || disc.width !== disc.height) throw new Error('Invalid vinyl texture')
    return url
  })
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
  await page.waitForFunction(
    (before) => getComputedStyle(document.querySelector('.discLabel')).transform !== before,
    moving,
  )
  assert.notEqual(await rotation(), moving)
  // The travelling waveform is independent of the playback head. Its bright
  // boundary and the stylus should both progress between two media ticks.
  const movement = await page.evaluate(async () => {
    const seek = document.querySelector('.waveSeek')
    const input = seek.querySelector('input')
    const mask = seek.querySelector('.waveMask')
    const arm = document.querySelector('.deckArm')
    const start = performance.now()
    let last, frames = 0, interpolated = 0
    do {
      await new Promise(requestAnimationFrame)
      const progress = mask ? getComputedStyle(mask).transform : getComputedStyle(seek).maskImage
      const angle = getComputedStyle(arm).transform
      if (last && last.time === input.value) {
        frames++
        if (last.progress !== progress && last.angle !== angle) interpolated++
      }
      last = { time: input.value, progress, angle }
    } while (performance.now() - start < 600 || (frames < 3 && performance.now() - start < 2400))
    return { frames, interpolated }
  })
  assert(movement.interpolated > 0, JSON.stringify(movement))
  const waitForPlaybackMotion = (enabled) => page.waitForFunction(
    (playing) => ['.waveMask', '.waveSeek svg', '.deckArm'].every((selector) => {
      const el = document.querySelector(selector)
      return el && el.getAnimations().filter((anim) => anim.playState === 'running').length === Number(playing)
    }),
    enabled,
  )
  await page.evaluate(() => {
    window.waveBeforeMinimize = document.querySelector('.waveSeek svg').getAnimations()[0]
    window.setMinimized(true)
  })
  await room.locator('.turntable[data-spin=off]').waitFor()
  await waitForPlaybackMotion(false)
  await page.evaluate(() => window.setMinimized(false))
  await room.locator('.turntable[data-spin=on]').waitFor()
  await waitForPlaybackMotion(true)
  assert(await page.evaluate(() =>
    document.querySelector('.waveSeek svg').getAnimations()[0] === window.waveBeforeMinimize,
  ))
  console.log('PASS continuous playhead and stylus movement, suspended and restored with the window')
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
  await radio(room, 'Текст').click()
  const sheet = room.locator('.lyrics')
  const active = sheet.locator('button.current')
  await active.waitFor()
  assert.equal(await active.innerText(), 'Sample 22')
  const centered = () => page.waitForFunction(() => {
    const container = document.querySelector('.lyrics').getBoundingClientRect()
    const line = document.querySelector('.lyrics .current').getBoundingClientRect()
    return Math.abs(line.y + line.height / 2 - container.y - container.height / 2) <= 1
  })
  await centered()
  const beforeScroll = await sheet.boundingBox()
  await sheet.dispatchEvent('wheel', { deltaY: 3 })
  const follow = button(room, 'К текущей строке')
  await follow.waitFor()
  assert.deepEqual(await sheet.boundingBox(), beforeScroll, 'The return action shifted the lyrics')
  await seek.fill('9')
  await page.waitForFunction(() => document.querySelector('.lyrics button.current')?.textContent === 'Sample 9')
  await follow.click()
  await centered()
  assert.equal(await active.getAttribute('aria-current'), 'true')
  assert(await active.evaluate((el) => el === document.activeElement))
  console.log('PASS lyric alignment, manual browsing and keyboard focus on return')
  await radio(room, 'Винил').click()
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await deck.press('Enter')
  await page.locator('footer .mainPlay[aria-label="Пауза"]').waitFor()
  assert.equal(await rotation(), 'none')
  assert.equal(await deck.getAttribute('data-spin'), 'off')
  await waitForPlaybackMotion(false)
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
  await button(page, 'Во весь экран').click()
  await page.locator('.windowBtns .expand[aria-pressed=true]').waitFor()
  await page.waitForTimeout(3100)
  await visible()
  await assertFits()
  await snapshot('idle')
  assert.ok(await button(room, 'Вернуться к списку').isVisible())
  assert.ok(await page.locator('.libraryTabs').isVisible())
  await button(page, 'Выйти из полноэкранного режима').click()
  await page.locator('.windowBtns .expand[aria-pressed=false]').waitFor()
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await page.keyboard.press('F11')
  await page.locator('.windowBtns .expand[aria-pressed=true]').waitFor()
  await page.keyboard.press('Tab')
  await page.waitForTimeout(3100)
  await visible()
  await page.keyboard.press('Escape')
  await room.waitFor({ state: 'detached' })
  await page.locator('.windowBtns .expand[aria-pressed=false]').waitFor()
  assert.deepEqual(await page.evaluate(() => window.windowCalls.filter((s) => /fullscreen/i.test(s))), [
    'toggleFullscreen', 'toggleFullscreen', 'toggleFullscreen', 'exitFullscreen',
  ])
  console.log('PASS persistent controls and sidebar, green window button, F11, keyboard focus and Escape')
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
