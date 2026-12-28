import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'

// Only this in-memory profile is accessible. No native host or network.
function installBridge(language) {
  const account = { uid: '123', name: 'Test' }
  const deviceId = 'a'.repeat(32)
  const state = {
    settings: { language, updates: false, originals: false },
    volume: 0,
    queue: [
      {
        id: '21',
        title: 'After Midnight',
        artist: 'Silver Tide',
        seconds: 33,
        cover: location.origin + '/icon.png',
      },
    ],
    position: 0,
    journal: Array.from({ length: 456 }, (_, i) => ({
      title: 'Private title ' + (i % 68),
      artist: 'Private artist',
      at: Date.now() - i * i * 12000,
    })),
  }
  const playlists = [
    { id: 'one', title: 'Violet Dreams', tracks: [] },
    { id: 'two', title: 'Midnight '.repeat(15), tracks: [] },
  ]
  const cloud = {
    status: { connected: true, deviceId, cached: [], local: [] },
    info: { deviceId, devices: [], account },
    files: { files: [] },
    copies: { backups: [] },
    state: { revision: 1, data: { playlists, queue: [], position: 0, time: 0 } },
    owned: [],
  }
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen() {} },
    core: {
      async invoke(method, payload) {
        if (method === 'export_replay') {
          window.replayBytes = payload
          return true
        }
        const { name, args } = payload
        switch (name) {
          case 'init':
            return location.origin + '/'
          case 'profileOpen':
            return { epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [], account }
          case 'account':
            return account
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite':
            Object.assign(state, args[0].value)
            return
          case 'playlists':
            return { items: [] }
          case 'chart':
          case 'favorites':
            return []
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'device':
            return { id: 'test', name: 'Test' }
          case 'stream':
            return { url: location.origin + '/fixture.wav', tag: 'Wave' }
          case 'listenSummary':
            return { ms: 1998560000 }
          case 'cloud':
            return structuredClone(cloud[args[0].request.op])
          default:
            return null
        }
      },
    },
  }
}

async function snapshot(page, name) {
  if (process.env.SETTINGS_SHOTS === '1') {
    const lang = await page.locator('html').getAttribute('lang')
    await page.screenshot({ path: '.cache/v310/' + name + '-' + lang + '.png' })
  }
}

async function checkPlayback(page) {
  const row = page.locator('.returnRow')
  const toggle = row.locator('button.icon')
  const wave = page.locator('footer .waveSeek')
  const seek = wave.locator('input')
  await row.scrollIntoViewIfNeeded()
  await page.locator('.sharedLens').waitFor({ state: 'attached' })
  const next = page.locator('footer [data-next-track]')
  await next.hover()
  await page.waitForFunction(() => document.querySelector('.sharedLens').style.visibility === 'visible')
  const duringZoom = await next.evaluate(async (button) => {
    const lens = document.querySelector('.sharedLens')
    document.documentElement.dataset.windowZoom = ''
    window.dispatchEvent(new Event('window-zoom-start'))
    try {
      button.dispatchEvent(new PointerEvent('pointerover', { bubbles: true }))
      await new Promise(requestAnimationFrame)
      return getComputedStyle(lens).visibility
    } finally {
      delete document.documentElement.dataset.windowZoom
      window.dispatchEvent(new Event('window-zoom-end'))
    }
  })
  assert.equal(duringZoom, 'hidden', 'A viewport-fixed lens followed a scaling window')
  const bounds = await row.boundingBox()
  for (const fraction of [0.02, 0.1, 0.3, 0.5, 0.75, 0.9, 0.975]) {
    await page.mouse.move(bounds.x + bounds.width * fraction, bounds.y + bounds.height / 2)
    const clean = await row.evaluate(async (card) => {
      await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)))
      const lens = document.querySelector('.sharedLens')
      return (
        card.matches(':hover') &&
        !card.matches('[data-lit]') &&
        !card.querySelector('[data-lit]') &&
        !!lens &&
        (getComputedStyle(lens).visibility === 'hidden' || getComputedStyle(lens).opacity === '0')
      )
    })
    assert(clean, 'Unwanted overlay on the resume card at ' + fraction)
    if (fraction === 0.3) await snapshot(page, 'resume')
  }
  await toggle.click()
  await page.waitForFunction(() => Number(document.querySelector('footer .waveSeek input').value) > 0.1)
  const geometry = await wave.evaluate((el) => {
    const svg = el.querySelector('svg')
    const pattern = svg.querySelector('pattern')
    const path = pattern.querySelector('path')
    const pitch = pattern.width.baseVal.value
    const anim = svg.getAnimations()[0]
    window.waveAnimation = anim
    const end = anim.effect.getKeyframes().at(-1)
    function heightAt(x) {
      let a = 0,
        b = path.getTotalLength()
      for (let i = 0; i < 20; i++) {
        const mid = (a + b) / 2
        if (path.getPointAtLength(mid).x > x) b = mid
        else a = mid
      }
      return path.getPointAtLength(a).y
    }
    return {
      gap: Math.abs(heightAt(0) - heightAt(pitch)),
      overlap: svg.getBoundingClientRect().width - el.getBoundingClientRect().width,
      pitch,
      distance: -new DOMMatrix(end.transform).m41,
      repeats: anim.effect.getTiming().iterations === Infinity,
      time: anim.currentTime,
    }
  })
  assert(geometry.gap < 0.05 && geometry.overlap >= geometry.pitch - 0.5, JSON.stringify(geometry))
  assert(geometry.repeats && geometry.pitch === geometry.distance)
  await page.waitForFunction((start) => window.waveAnimation.currentTime > start + 75, geometry.time)
  const area = await seek.boundingBox()
  await seek.click({ position: { x: area.width * 0.57, y: area.height / 2 } })
  await page.waitForFunction(
    () => parseFloat(document.querySelector('.waveSeek').style.getPropertyValue('--position')) > 50,
  )
  const progress = await wave.evaluate((el) => {
    const input = el.querySelector('input')
    return {
      position: parseFloat(el.style.getPropertyValue('--position')),
      expected: (100 * input.valueAsNumber) / Number(input.max),
      uninterrupted: el.querySelector('svg').getAnimations()[0] === window.waveAnimation,
      mask: getComputedStyle(el.querySelector('.waveMask')).maskImage,
    }
  })
  assert(
    progress.position < 75 && Math.abs(progress.expected - progress.position) < 0.2,
    JSON.stringify(progress),
  )
  assert(progress.uninterrupted && progress.mask.includes('linear-gradient'))
  await page.mouse.move(400, 25)
  await snapshot(page, 'wave')
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.waitForFunction(() => !document.querySelector('.waveSeek svg').getAnimations().length)
  await seek.press('Home')
  await page.waitForFunction(() => Number(document.querySelector('.waveSeek input').value) < 5)
  await toggle.click()
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await page.waitForFunction(() => document.querySelector('.waveSeek svg').getAnimations().length > 0)
  console.log('PASS resume card sweep, silent playback, continuous wave, seek and reduced motion')
}

async function checkWindowButtons(page) {
  const controls = page.locator('.windowBtns > button')
  await controls.first().waitFor()
  const boxes = () =>
    controls.evaluateAll((items) =>
      items.map((button) => {
        const { x, y, width, height } = button.getBoundingClientRect()
        return [x + width / 2, y + height / 2, width, height]
      }),
    )
  const initial = await boxes()
  assert.equal(initial.length, 3)
  const [x, y] = initial[0]
  const atRest = () =>
    page.waitForFunction(() =>
      [...document.querySelectorAll('.windowBtns svg')].every(
        (svg) => svg.getBoundingClientRect().width === 12,
      ),
    )
  await page.mouse.move(x, y + 32)
  await page.waitForFunction(
    () => document.querySelector('.windowBtns svg').getBoundingClientRect().width > 13,
  )
  for (const i of [0, 2, 1]) {
    await page.mouse.move(initial[i][0], initial[i][1])
    await page.waitForFunction((index) => {
      const buttons = [...document.querySelectorAll('.windowBtns button')]
      const sizes = buttons.map((b) => b.querySelector('svg').getBoundingClientRect().width)
      return (
        sizes[index] > 16.65 &&
        sizes[index] <= 17 &&
        sizes.every((value, i) => i === index || (value > 12 && value < sizes[index] - 1)) &&
        Number(getComputedStyle(buttons[index], '::before').scale) > 1.38
      )
    }, i)
  }
  assert.deepEqual(await boxes(), initial, 'Magnification moved the hit targets')
  await page.mouse.move(400, 300)
  await atRest()
  await controls.first().focus()
  await page.keyboard.press('Tab')
  await page.waitForFunction(
    () => document.querySelector('.windowBtns .hide:focus-visible svg')?.getBoundingClientRect().width > 16,
  )
  await page.keyboard.press('Tab')
  await page.keyboard.press('Tab')
  await atRest()
  await page.mouse.move(x, y)
  await page.waitForFunction(
    () => document.querySelector('.windowBtns svg').getBoundingClientRect().width > 16,
  )
  await page.evaluate(() => window.dispatchEvent(new Event('blur')))
  await atRest()
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.mouse.move(initial[2][0], y)
  await page.evaluate(
    () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
  )
  await atRest()
  assert(await controls.evaluateAll((items) => items.every((b) => !b.style.getPropertyValue('--dot-scale'))))
  await page.mouse.move(400, 300)
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  console.log('PASS window controls, proximity, stable hit targets, keyboard, reset and reduced motion')
}

async function checkReplay(page, en) {
  await page.getByRole('button', { name: en ? 'Open Replay' : 'Открыть Replay', exact: true }).click()
  const panel = page.getByRole('dialog', { name: 'Replay' })
  await panel.getByLabel(en ? 'Replay period' : 'Период Replay').selectOption('Всё')
  const canvas = panel.locator('canvas[role=img]')
  await canvas.waitFor()
  assert.doesNotMatch(await canvas.getAttribute('aria-label'), /Private/)
  await panel.getByRole('button', { name: en ? 'Save PNG' : 'Сохранить PNG' }).click()
  await page.waitForFunction(() => window.replayBytes?.length)
  const stats = await canvas.evaluate(async (preview) => {
    const bytes = window.replayBytes
    const png = await createImageBitmap(new Blob([bytes], { type: 'image/png' }))
    const copy = new OffscreenCanvas(png.width, png.height).getContext('2d')
    copy.drawImage(png, 0, 0)
    const pixels = (ctx) => ctx.getImageData(0, 0, png.width, png.height).data
    const image = pixels(copy),
      original = pixels(preview.getContext('2d'))
    let mismatched = 0,
      tinted = 0
    for (let i = 0; i < image.length; i += 4) {
      if (image[i] !== image[i + 1] || image[i] !== image[i + 2]) tinted++
      for (let j = i; j < i + 4; j++) if (image[j] !== original[j]) mismatched++
    }
    const result = { width: png.width, height: png.height, tinted, mismatched, bytes: bytes.length }
    png.close()
    return result
  })
  const { bytes, ...pixels } = stats
  await panel.getByText(en ? 'Card saved' : 'Карточка сохранена', { exact: true }).waitFor()
  const decorated = await page.locator('[data-glass-host] > canvas').evaluateAll((layers) =>
    layers
      .filter((layer) => {
        const style = getComputedStyle(layer)
        return style.borderTopWidth !== '0px' || style.boxShadow !== 'none'
      })
      .map((layer) => layer.parentElement.className),
  )
  assert.deepEqual(decorated, [], 'Glass layers must not inherit the Replay poster border or shadow')
  await snapshot(page, 'replay')
  assert(bytes <= 2 * 1024 * 1024)
  assert.deepEqual(pixels, { width: 1080, height: 1350, tinted: 0, mismatched: 0 })
  await page.keyboard.press('Escape')
  await panel.waitFor({ state: 'hidden' })
  console.log('PASS', en ? 'en' : 'ru', 'Replay preview matches grayscale 1080x1350 PNG, bytes:', bytes)
}

async function check(browser, language) {
  const en = language === 'en'
  const page = await browser.newPage({
    viewport: { width: en ? 880 : 1190, height: 800 },
    serviceWorkers: 'block',
  })
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  page.setDefaultTimeout(12000)
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.addInitScript(installBridge, language)
  await page.goto(origin)
  await checkWindowButtons(page)
  await checkPlayback(page)
  await checkReplay(page, en)
  const button = (name) => page.locator('aside').getByRole('button', { name, exact: true })
  await button(en ? 'Settings' : 'Настройки').click()
  await button(en ? 'Performance' : 'Производительность').click()
  assert.equal(
    await page.getByRole('switch', { name: en ? 'Power saving mode' : 'Экономичный режим' }).isChecked(),
    false,
  )
  await button(en ? 'Interface' : 'Интерфейс').click()
  assert.equal(
    await page.getByRole('switch', { name: en ? 'Interface sounds' : 'Звуки интерфейса' }).isChecked(),
    false,
  )
  const transparency = page.locator('.prefBody').getByRole('slider', {
    name: en ? /^Glass transparency · \d+ %$/ : /^Прозрачность стекла · \d+ %$/,
  })
  assert.equal(await transparency.inputValue(), '100')
  await snapshot(page, 'settings')
  await button(en ? 'Account' : 'Аккаунт').click()
  const details = page.locator('.personalCloud details').filter({
    hasText: en ? 'Playlists and queue' : 'Плейлисты и очередь',
  })
  const header = details.locator('summary')
  await header.press('Space')
  const picker = details.getByRole('combobox', { name: en ? 'Keep available offline' : 'Обновлять офлайн' })
  await picker.waitFor()
  assert.equal(await picker.evaluate((s) => getComputedStyle(s).appearance), 'base-select')
  await picker.locator('..').click({ position: { x: 25, y: 20 } })
  await details.locator('select:open').waitFor()
  await snapshot(page, 'cloud')
  const visibleLens = await page.evaluate(() => {
    document.dispatchEvent(new Event('scroll'))
    const lens = document.querySelector('.sharedLens')
    return lens && (lens.getAnimations().length > 0 || getComputedStyle(lens).opacity !== '0')
  })
  assert.equal(visibleLens, false, 'A glass overlay remained on a row after scrolling')
  await page.keyboard.press('Escape')
  assert.equal(await picker.inputValue(), '')
  assert(await picker.evaluate((s) => document.activeElement === s && !s.matches(':open')))
  await picker.press('Space')
  await details.locator('select:open').waitFor()
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('Enter')
  await page.waitForFunction(
    async () => (await window.music.call('storageRead')).settings.personalList === 'one',
  )
  assert.equal(await picker.inputValue(), 'one')
  await picker.selectOption('two')
  assert.equal(await picker.inputValue(), 'two')
  for (const width of [870, 390]) {
    await page.setViewportSize({ width, height: 825 })
    assert(await details.evaluate((el) => el.scrollWidth <= el.clientWidth + 1), 'Overflow at ' + width)
  }
  await header.press('Enter')
  assert.equal(await details.evaluate((el) => el.open), false)
  await page.setViewportSize({ width: 1040, height: 825 })
  await button(en ? 'Sound' : 'Звук').click()
  const profile = page.getByLabel(en ? 'Headphone profile' : 'Профиль наушников')
  await profile.selectOption({ index: 1 })
  assert.notEqual(await profile.inputValue(), '')
  await button(en ? 'Interface' : 'Интерфейс').click()
  const locale = page.getByRole('combobox', { name: en ? 'Interface language' : 'Язык интерфейса' })
  await locale.selectOption(en ? 'ru' : 'en')
  await button(en ? 'Интерфейс' : 'Interface').waitFor()
  assert.deepEqual(errors, [])
  await page.close()
  console.log(
    'PASS',
    language,
    'settings, cloud picker, keyboard, scrolling, narrow layout and locale switch',
  )
}

const browser = await chromium.launch({
  ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
  headless: true,
  args: ['--mute-audio', '--disable-background-networking'],
})
try {
  for (const language of ['ru', 'en']) await check(browser, language)
} finally {
  await browser.close()
}
