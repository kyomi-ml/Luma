// Build into an isolated folder and set NOCTLUME_TEST_DIST before running.
// The whole app, all RPCs and the browser-generated PNG/WebM are local.
import assert from 'node:assert/strict'
import { resolve } from 'node:path'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'

function install() {
  const mode = location.search.slice(1)
  const owner = mode === 'other' ? 8 : 7
  const settings = {
    sounds: false,
    updates: false,
    autoplay: false,
    motion: mode === 'recovery' || mode === 'video',
  }
  const state = {
    settings,
    volume: 0,
    files:
      mode === 'new'
        ? []
        : Array.from({ length: 155 }, (_, i) => ({
            id: 'local-' + i,
            file: String(i),
            artist: 'Fixture artist',
            title: 'Row ' + i,
          })),
  }
  if (mode === 'restore' || mode === 'other')
    Object.assign(state, JSON.parse(sessionStorage.getItem('snapshot')))
  if (mode === 'recovery') localStorage.setItem('noctlume.fabric-start', '2')
  const f = (window.fixture = { state, opened: [], gates: {}, hold: mode === 'slow' })
  const wait = (name) =>
    f.hold
      ? new Promise((resolve) => {
          f.gates[name] = resolve
        })
      : Promise.resolve()
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: {
      listen(name, fn) {
        f.emit = fn
      },
    },
    core: {
      async invoke(method, { name, args }) {
        switch (name) {
          case 'init':
            return location.origin + '/'
          case 'profileOpen':
            await wait('profile')
            if (mode === 'new' && !args.length) return { needSnapshot: true }
            return {
              epoch: 1,
              owner,
              name: 'Private profile',
              unowned: [],
              groups: {},
              shared: [],
              people: [],
            }
          case 'storageMount':
            return wait('mount')
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite':
            Object.assign(state, structuredClone(args[0].value))
            return
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'chart':
            return []
          case 'device':
            await wait('device')
            return { id: 'silent', name: 'Fixture device' }
          case 'saveDocument':
            f.exported = args[0]
            return true
          default:
            return null
        }
      },
    },
  }
}

async function syntheticMaterial(video) {
  const canvas = document.createElement('canvas')
  canvas.width = 120
  canvas.height = 68
  const ctx = canvas.getContext('2d')
  ctx.fillStyle = '#ececec'
  ctx.fillRect(0, 0, canvas.width, canvas.height)
  const bytes = async (blob) => Array.from(new Uint8Array(await blob.arrayBuffer()))
  if (!video) return bytes(await new Promise((resolve) => canvas.toBlob(resolve)))
  // Package four browser-encoded VP8 stills into a one-second silent WebM.
  // A headless WebView may suspend captureStream when the tab has no display.
  const ascii = (s) => Array.from(new TextEncoder().encode(s))
  const tag = (id, ...children) => {
    const data = children.flat()
    const size = data.length < 127 ? [128 | data.length] : [64 | (data.length >> 8), data.length & 255]
    return [...id.match(/../g).map((pair) => parseInt(pair, 16)), ...size, ...data]
  }
  const header = tag(
    '1a45dfa3',
    tag('4286', 1),
    tag('42f7', 1),
    tag('42f2', 4),
    tag('42f3', 8),
    tag('4282', ascii('webm')),
    tag('4287', 2),
    tag('4285', 2),
  )
  const duration = new ArrayBuffer(8)
  new DataView(duration).setFloat64(0, 1000)
  const info = tag(
    '1549a966',
    tag('2ad7b1', 15, 66, 64),
    tag('4d80', ascii('fixture')),
    tag('5741', ascii('fixture')),
    tag('4489', Array.from(new Uint8Array(duration))),
  )
  const track = tag(
    '1654ae6b',
    tag(
      'ae',
      tag('d7', 1),
      tag('73c5', 1),
      tag('83', 1),
      tag('86', ascii('V_VP8')),
      tag('23e383', 14, 230, 178, 128),
      tag('e0', tag('b0', canvas.width), tag('ba', canvas.height)),
    ),
  )
  const frames = []
  for (let i = 0; i < 4; i++) {
    ctx.fillStyle = i % 2 ? '#202020' : '#303030'
    ctx.fillRect(0, 0, canvas.width, canvas.height)
    const webp = await bytes(await new Promise((resolve) => canvas.toBlob(resolve, 'image/webp', 0.8)))
    const vp8 = String.fromCharCode(...webp).indexOf('VP8 ')
    if (vp8 < 0) throw Error('Expected a VP8 frame: ' + webp.slice(0, 25))
    const time = i * 250
    frames.push(tag('a3', 129, time >> 8, time & 255, 128, webp.slice(vp8 + 8)))
  }
  return [...header, ...tag('18538067', info, track, tag('1f43b675', tag('e7', 0), ...frames))]
}

const browser = await chromium.launch({
  ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
  headless: true,
  args: ['--disable-background-networking', '--mute-audio'],
})
try {
  const page = await browser.newPage({ viewport: { width: 1130, height: 760 }, serviceWorkers: 'block' })
  page.setDefaultTimeout(6000)
  const errors = []
  page.on('pageerror', (e) => {
    errors.push(e.message)
    console.error(e.message)
  })
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.addInitScript(install)
  const run = (fn) => page.evaluate(fn)
  const until = (fn) => page.waitForFunction(fn)
  const panel = page.locator('.prefBody')
  const wizard = page.locator('.appearanceDialog')
  const button = (parent, name) => parent.getByRole('button', { name, exact: true })
  const shell = page.locator('.shell')
  const shot = async (name) => {
    if (process.env.NOCTLUME_TEST_SHOTS === '1')
      await page.screenshot({
        path: resolve(import.meta.dirname, '../.cache/queue-test/appearance-' + name + '.png'),
      })
  }
  async function visit(name) {
    await page.goto(origin + '/?' + name)
    await shell.waitFor()
  }
  async function appearance() {
    await page.locator('aside .bottom [aria-label="Настройки"]').click()
    await page.locator('.prefsNav nav').getByText('Интерфейс', { exact: true }).click()
    await button(panel, 'Настроить главную и стекло').waitFor()
  }
  await page.goto(origin + '/?slow')
  await page.locator('[data-startup-stage=profile]').waitFor()
  await run(() => fixture.gates.profile())
  await page.locator('[data-startup-stage=library]').waitFor()
  await until(() => fixture.gates.mount)
  await run(() => fixture.gates.mount())
  await shell.waitFor()
  await page.locator('.startupOutput').waitFor()
  await run(() => {
    fixture.hold = false
    fixture.gates.device()
  })
  await page.locator('.startupOutput').waitFor({ state: 'hidden' })
  await page.locator('.releaseHighlights').waitFor()
  await until(() => fixture.state.settings.releaseSeen)
  await run(() => sessionStorage.setItem('snapshot', JSON.stringify(fixture.state)))
  await visit('restore')
  assert.equal(await page.locator('.releaseHighlights').count(), 0)
  await visit('recovery')
  await page.locator('.appearanceOffer').waitFor()
  assert.equal(await page.locator('.fabric canvas').count(), 0)
  await button(page, 'Оставить статичный фон').click()
  await until(() => fixture.state.settings.backgroundMotion === false)
  assert.equal(await run(() => localStorage.getItem('noctlume.fabric-start')), null)
  console.log('PASS profile, library and output readiness, one release card and startup recovery')

  await visit('new')
  await button(page.locator('.homeStart'), 'Мои файлы').click()
  await page.locator('.appearanceOffer').waitFor()
  assert(await run(() => document.activeElement.matches('[data-start-action]')))
  const launch = button(page.locator('.appearanceOffer'), 'Настроить главную и стекло')
  await launch.click()
  await wizard.waitFor()
  await wizard.locator('[role=radio][aria-checked=true]').press('ArrowRight')
  assert.equal(await shell.getAttribute('data-palette'), 'silver')
  assert.equal(await run(() => fixture.state.settings.silver), undefined)
  await wizard.locator('[role=radio][aria-checked=true]').press('Enter')
  await wizard.getByText('С чего начать главную').waitFor()
  await page.keyboard.press('Escape')
  await wizard.getByText('Выберите стекло').waitFor()
  await page.keyboard.press('Escape')
  await wizard.waitFor({ state: 'hidden' })
  await until(() => document.activeElement.closest('.appearanceOffer'))
  assert.equal(await shell.getAttribute('data-palette'), 'graphite')
  assert.equal(await run(() => fixture.state.homeLayout), undefined)
  await launch.click()
  await page.keyboard.press('ArrowLeft')
  await page.keyboard.press('Enter')
  await page.keyboard.press('ArrowRight')
  await page.keyboard.press('Enter')
  await until(
    () => fixture.state.settings.silver === 'black' && fixture.state.homeLayout?.order[0] === 'wave',
  )
  console.log('PASS optional first-run setup, real palette preview, keyboard, discard, focus and apply')

  await visit('settings')
  await appearance()
  const guide = button(panel, 'Настроить главную и стекло')
  await panel.getByLabel('Палитра').selectOption('silver')
  await panel.getByLabel(/Прозрачность стекла/).fill('37')
  await panel.getByLabel('Плотность').selectOption('compact')
  await panel.getByLabel('Размер текста и кнопок').selectOption('150')
  await guide.click()
  await wizard.waitFor()
  assert.equal(await wizard.locator('[aria-checked=true]').textContent(), 'Серебро')
  await shot('guide')
  await page.keyboard.press('Escape')
  await wizard.waitFor({ state: 'hidden' })
  await until(() => document.activeElement.closest('.appearanceLinks'))
  const themes = panel.locator('.appearanceDetails').filter({ hasText: 'Мои оформления' })
  await themes.locator('summary').click()
  await themes.getByLabel('Название оформления').fill('Personal name')
  await button(themes, 'Сохранить').click()
  await themes.locator('.savedTheme').waitFor()
  await button(themes, 'Экспорт оформления').click()
  await until(() => fixture.exported)
  const exported = await run(() => fixture.exported)
  assert.equal(exported.kind, 'theme')
  assert(!exported.text.includes('Private') && !exported.text.includes('Personal'))
  const json = JSON.parse(exported.text)
  assert.equal(json.look.glass, 37)
  const upload = (value) =>
    themes.locator('input[type=file]').setInputFiles({
      name: 'test.json',
      mimeType: 'application/json',
      buffer: Buffer.from(JSON.stringify(value)),
    })
  await upload({ ...json, token: 'unexpected' })
  await themes.getByText(/Выберите JSON оформления/).waitFor()
  await panel.getByLabel('Палитра').selectOption('graphite')
  await upload(json)
  await wizard.waitFor()
  assert.equal(await shell.getAttribute('data-palette'), 'silver')
  await button(wizard, 'Отмена').click()
  assert.equal(await shell.getAttribute('data-palette'), 'graphite')
  await button(themes, 'Personal name').click()
  await button(wizard, 'Применить').click()
  await until(() => fixture.state.settings.silver === 'silver')
  await button(panel, 'Вернуть прежний вид').click()
  await until(() => fixture.state.settings.silver === 'graphite')
  for (const [width, height] of [
    [1130, 760],
    [870, 600],
    [320, 840],
  ]) {
    await page.setViewportSize({ width, height })
    await page.waitForTimeout(140)
    await shot('scale-' + width)
    const overflow = await page.locator('main').evaluate((el) => el.scrollWidth - el.clientWidth)
    assert(overflow < 3, 'main horizontal overflow ' + width + ': ' + overflow)
  }
  await page.setViewportSize({ width: 1130, height: 760 })
  console.log('PASS saved looks, export boundary, strict import, undo and 150% layout')
  const mediaDetails = panel.locator('.appearanceDetails').filter({ hasText: 'Свой фон' })
  async function chooseBackdrop(video, invalid = false) {
    const bytes = invalid ? [1, 2, 3] : await page.evaluate(syntheticMaterial, video)
    await mediaDetails.locator('input[type=file]').setInputFiles({
      name: video ? 'background.webm' : 'private.png',
      mimeType: video ? 'video/webm' : 'image/png',
      buffer: Buffer.from(bytes),
    })
  }
  await mediaDetails.locator('summary').click()
  await chooseBackdrop(false, true)
  await mediaDetails.getByText(/Не удалось открыть фон/).waitFor()
  await chooseBackdrop(false)
  await mediaDetails.locator('.materialPreview img').waitFor()
  await button(mediaDetails, 'Отмена').click()
  assert.equal(await run(() => fixture.state.settings.materialId), undefined)
  await chooseBackdrop(false)
  await button(mediaDetails, 'Применить').click()
  await page.locator('.shell > .localFabric img').waitFor()
  await until(() => fixture.state.settings.materialId)
  const record = await run(() => JSON.stringify(fixture.state))
  assert(!record.includes('private.png') && !record.includes('blob:'))
  await run(() => sessionStorage.setItem('snapshot', JSON.stringify(fixture.state)))
  await visit('other')
  await appearance()
  await mediaDetails.locator('summary').click()
  await mediaDetails.getByText(/Фон недоступен/).waitFor()
  assert.equal(await page.locator('.shell > .localFabric').count(), 0)
  await visit('restore')
  await page.locator('.shell > .localFabric img').waitFor()
  await appearance()
  await mediaDetails.locator('summary').click()
  await button(mediaDetails, 'Вернуть стандартный фон').click()
  await button(mediaDetails, 'Удалить локальную копию').click()
  await until(() => fixture.state.settings.materialId === null)
  await visit('restore')
  await appearance()
  await mediaDetails.locator('summary').click()
  await mediaDetails.getByText(/Фон недоступен/).waitFor()
  console.log('PASS rejected input, preview/cancel, private profile isolation, restore and delete')

  await visit('video')
  await appearance()
  await mediaDetails.locator('summary').click()
  await chooseBackdrop(true)
  await button(mediaDetails, 'Применить').click()
  await until(() => document.querySelector('.shell > .localFabric video')?.paused === false)
  assert(await run(() => [...document.querySelectorAll('video')].every((node) => node.muted && !node.volume)))
  await run(() => fixture.emit({ payload: { event: 'window-suspended', data: true } }))
  await until(() => document.querySelector('.shell > .localFabric video').paused)
  await run(() => fixture.emit({ payload: { event: 'window-suspended', data: false } }))
  await until(() => !document.querySelector('.shell > .localFabric video').paused)
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await until(() => document.querySelector('.shell > .localFabric video').paused)
  await page.emulateMedia({ forcedColors: 'active' })
  assert.equal(
    await page.locator('.shell > .localFabric').evaluate((node) => getComputedStyle(node).display),
    'none',
  )
  assert.deepEqual(errors, [])
  console.log('PASS muted video, window suspend/resume, reduced motion and forced colors')
} finally {
  await browser.close()
}
