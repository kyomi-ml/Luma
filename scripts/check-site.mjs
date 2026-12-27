import { chromium } from 'playwright-core'
import { readFileSync } from 'node:fs'
import assert from 'node:assert/strict'

const assets = new Map([
  ['/', [new URL('../cloud/site/index.html', import.meta.url), 'text/html; charset=utf-8']],
  ['/player.js', [new URL('../cloud/site/player.js', import.meta.url), 'text/javascript; charset=utf-8']],
  ['/icon.png', ['public/icon.png', 'image/png']],
  ['/home.png', ['docs/media/home.png', 'image/png']],
  ['/hero.png', ['docs/media/hero.png', 'image/png']],
  ['/preview.mp4', ['docs/media/preview.mp4', 'video/mp4']],
])
const live = process.argv.includes('--live')
const host = live ? 'https://music.yukihoshi.online' : 'https://noctlume.invalid'
const repo = 'https://github.com/kyomi-ml/noctlume'
const version = JSON.parse(readFileSync(new URL('../package.json', import.meta.url))).version
const errors = []
const files = new Map()

// Keep local runs offline. Simulate the byte ranges used by the video element.
async function serve(route) {
  const request = route.request()
  const url = new URL(request.url())
  if (url.origin !== host || !assets.has(url.pathname)) {
    errors.push('Unexpected request to ' + url.origin + url.pathname)
    return route.abort()
  }
  if (live) return route.continue()
  const [path, contentType] = assets.get(url.pathname)
  if (!files.has(path)) files.set(path, readFileSync(path))
  const data = files.get(path)
  const range = request.headers().range?.match(/^bytes=(\d+)-(\d*)$/)
  const start = range ? Number(range[1]) : 0
  const end = Math.min(data.length - 1, range?.[2] ? +range[2] : data.length - 1)
  if (start > end) return route.fulfill({ status: 416 })
  await route.fulfill({
    status: range ? 206 : 200,
    contentType,
    headers: {
      'Accept-Ranges': 'bytes',
      'Content-Security-Policy':
        "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self'; media-src 'self'; frame-ancestors 'none'",
      ...(range ? { 'Content-Range': 'bytes ' + start + '-' + end + '/' + data.length } : {}),
    },
    body: data.subarray(start, end + 1),
  })
}

async function checkPage(page, width, language) {
  const english = language === 'en'
  assert.equal(await page.locator('html').getAttribute('lang'), language)
  assert.equal(
    await page.locator('h1').innerText(),
    english ? 'Music player for Windows' : 'Плеер для Windows',
  )
  assert.match(
    await page.locator('.cloud').innerText(),
    english ? /invitation and a Yandex ID/ : /приглашение и Яндекс\sID/,
  )
  assert.match(await page.locator('.requirements').innerText(), /Windows x64.*WebView2/)
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width)
  assert(
    await page.locator('header a:not(.skip), .language, .variant, .primary').evaluateAll((links) =>
      links.every((link) => {
        const box = link.getBoundingClientRect()
        return (
          box.left >= 0 &&
          box.right <= innerWidth &&
          box.height >= 44 &&
          link.scrollWidth <= link.clientWidth + 1
        )
      }),
    ),
  )
  assert.equal(await page.locator('.window img').evaluate((img) => img.naturalWidth), 1330)
  assert.equal(await page.locator('nav a').first().getAttribute('href'), repo + '/releases/tag/v' + version)
  assert.equal(await page.locator('nav a').last().getAttribute('href'), repo)
  const urls = await page.locator('a[href$=".exe"]').evaluateAll((links) => links.map((link) => link.href))
  assert.deepEqual(
    urls,
    ['Portable', 'Setup', 'Offline'].map(
      (name) => repo + '/releases/download/v' + version + '/noctlume-' + version + '-' + name + '.exe',
    ),
  )
  assert.equal(await page.locator('.primary').getAttribute('href'), urls[0])
  const msi = page.locator('.variant[href$=".msi"]')
  assert.equal(await msi.count(), 1)
  assert.equal(
    await msi.getAttribute('href'),
    repo + '/releases/download/v' + version + '/noctlume-' + version + '-x64.msi',
  )
  assert.equal(await msi.locator('strong').innerText(), 'MSI x64')
  const description = await msi.locator('span').innerText()
  assert.match(description, english ? /Player included/ : /Плеер в комплекте/)
  assert.match(description, english ? /offline for the current user/ : /без сети для текущего пользователя/)
  assert.match(description, english ? /Requires WebView2 on this PC/ : /Нужен системный WebView2/)
  if (english) {
    const labels = await page.evaluate(() => [
      document.title,
      document.body.textContent,
      ...Array.from(document.querySelectorAll('[aria-label]:not(.language)'), (x) =>
        x.getAttribute('aria-label'),
      ),
      ...Array.from(document.images, (x) => x.alt),
      ...Array.from(document.querySelectorAll('meta'), (x) => x.content),
    ])
    assert.doesNotMatch(labels.join(' '), /[А-Яа-яЁё]/)
  }
}

const browser = await chromium.launch({ channel: 'chrome', headless: true, args: ['--mute-audio'] })
try {
  const page = await browser.newPage({ serviceWorkers: 'block' })
  page.setDefaultTimeout(15000)
  await page.route('**/*', serve)
  page.on('pageerror', (err) => errors.push(err.message))
  page.on('console', (line) => {
    if (line.type() === 'error') errors.push(line.text())
  })
  for (const [width, height] of [
    [1440, 900],
    [1024, 768],
    [390, 844],
    [320, 640],
  ]) {
    await page.setViewportSize({ width, height })
    await page.goto(host)
    const video = page.locator('video')
    assert(await video.evaluate((v) => v.paused && !v.muted))
    await checkPage(page, width, 'ru')
    const change = page.locator('.language')
    await change.focus()
    await page.keyboard.press('Enter')
    await checkPage(page, width, 'en')
    if (width === 1440) {
      await page.reload()
      await checkPage(page, width, 'en')
    }
    const english = width === 1440 || width === 320
    if (!english) await change.click()
    await page.getByRole('button', { name: english ? 'Watch overview' : 'Смотреть обзор' }).click()
    await page.locator('#film:popover-open').waitFor()
    await page.waitForFunction(() => document.querySelector('video').currentTime > 0.6)
    const result = await video.evaluate((v) => ({
      width: v.videoWidth,
      height: v.videoHeight,
      duration: v.duration,
      active: !v.muted && !v.paused && v.volume > 0,
      audio: v.webkitAudioDecodedByteCount,
    }))
    assert.equal(result.width, 1920)
    assert.equal(result.height, 1080)
    assert(result.duration > 29 && result.duration < 31 && result.active && result.audio > 0)
    if (width === 1440 || width === 390) await page.keyboard.press('Escape')
    else await page.getByRole('button', { name: english ? 'Close overview' : 'Закрыть обзор' }).click()
    await page.locator('#film').waitFor({ state: 'hidden' })
    assert(await video.evaluate((v) => v.paused))
    if (english) await change.click()
    await checkPage(page, width, 'ru')
    console.log('PASS', width, 'px, RU/EN, EXE and MSI x64 links, playback, decoded audio and pause on close')
  }
  await page.addInitScript(() =>
    Object.defineProperty(window, 'localStorage', {
      get() {
        throw new DOMException('Storage denied', 'SecurityError')
      },
    }),
  )
  await page.goto(host)
  await page.getByRole('button', { name: 'Switch to English' }).click()
  await checkPage(page, 320, 'en')
  assert.deepEqual(errors, [])
} finally {
  await browser.close()
}
