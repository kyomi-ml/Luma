import { chromium } from 'playwright-core'
import { readFileSync } from 'node:fs'
import assert from 'node:assert/strict'
import { assertEnglishCloudCopy } from './check-cloud-copy.mjs'

const assets = new Map([
  ['/', [new URL('../cloud/site/index.html', import.meta.url), 'text/html; charset=utf-8']],
  ['/player-302.js', [new URL('../cloud/site/player.js', import.meta.url), 'text/javascript; charset=utf-8']],
  ['/icon.png', ['public/icon.png', 'image/png']],
  ['/home-322.jpg', ['docs/media/home-322.jpg', 'image/jpeg']],
  ['/vinyl-322.png', ['docs/media/vinyl-322.png', 'image/png']],
  ['/preview-322.mp4', ['docs/media/preview.mp4', 'video/mp4']],
])
const live = process.argv.includes('--live')
const host = live ? 'https://music.yukihoshi.online' : 'https://luma.invalid'
const repo = 'https://github.com/kyomi-ml/Luma'
const version = JSON.parse(readFileSync(new URL('../package.json', import.meta.url))).version
// The tour, screenshots and icon were published with 3.2.2.
const mediaVersion = '3.2.2'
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
    await page.locator('.local').innerText(),
    english ? /library stays on this PC/ : /хранится на этом ПК/,
  )
  assert.match(await page.locator('.requirements').innerText(), /Windows x64.*Vulkan.*DirectX 12/)
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width)
  const targets = await page.locator('header a:visible, .language, .links a, .primary, .watch:visible').evaluateAll((links) =>
    links.map((link) => {
      const { left, right, height } = link.getBoundingClientRect()
      return { label: link.innerText, left, right, height, overflow: link.scrollWidth - link.clientWidth }
    }),
  )
  for (const t of targets) {
    assert(t.left >= 0 && t.right <= width && t.height >= 44 && t.overflow <= 1, JSON.stringify({ width, language, ...t }))
  }
  assert.equal(await page.locator('.hero .window img').evaluate((img) => img.naturalWidth), 1330)
  const image = '/vinyl-322.png'
  assert.equal(await page.locator('.hero .window img').getAttribute('src'), image)
  assert.equal(await page.locator('.hero .window').getAttribute('href'), image)
  assert.equal(await page.locator('meta[property="og:image"]').getAttribute('content'), 'https://music.yukihoshi.online' + image)
  assert.equal(await page.locator('video').getAttribute('poster'), image)
  assert.equal(await page.locator('.explore .window').getAttribute('href'), '/home-322.jpg')
  assert.equal(await page.locator('.explore img').getAttribute('src'), '/home-322.jpg')
  const icon = '/icon.png?v=' + mediaVersion.replaceAll('.', '')
  assert.equal(await page.locator('link[rel="icon"]').getAttribute('href'), icon)
  assert.equal(await page.locator('.brand img').getAttribute('src'), icon)
  assert(await page.locator('.brand img').evaluate(async (img) => {
    await img.decode()
    return img.naturalWidth > 0 && img.naturalWidth === img.naturalHeight
  }))
  assert.equal(await page.locator('nav a').first().getAttribute('href'), repo + '/releases/tag/v' + version)
  assert.equal(await page.locator('nav a').last().getAttribute('href'), repo)
  assert.equal(await page.locator('a[href$=".exe"]').count(), 0)
  const msi = page.locator('a[href$=".msi"]')
  assert.equal(await msi.count(), 1)
  assert.equal(await msi.getAttribute('href'), repo + '/releases/download/v' + version + '/Luma-' + version + '-x64.msi')
  assert.equal(await msi.innerText(), english ? 'Download MSI' : 'Скачать MSI')
  assert.equal(await page.locator('a[href$="/SHA256SUMS.txt"]').getAttribute('href'), repo + '/releases/download/v' + version + '/SHA256SUMS.txt')
  assert.match(await page.locator('.requirements').innerText(), english ? /Unsigned/ : /Без подписи/)
  assert.equal(await page.locator('.brand').innerText(), 'Luma')
  assert.match(await page.title(), /^Luma /)
  assert((await page.locator('meta[property="og:title"]').getAttribute('content')).startsWith('Luma ' + version))
  assert.equal(await page.locator('#film-title').textContent(), 'Luma ' + mediaVersion + (english
    ? ' · 30 seconds with sound' : ' · 30 секунд со звуком'))
  assert.equal(await page.locator('video').getAttribute('src'), '/preview-322.mp4')
  assert.equal(await page.locator('a.watch').getAttribute('href'), '/preview-322.mp4')
  assert.equal(await page.locator('video a').getAttribute('href'), '/preview-322.mp4')
  assert.equal(await page.locator('details').count(), 5)
  assert.equal(await page.locator('.eyebrow').innerText(), 'Windows x64 · ' + version)
  const migration = await page.locator('details').first().textContent()
  assert(migration.includes('Luma ' + version))
  assert.match(migration, /Rust/)
  assert.match(migration, english
    ? /current lyric line in Discord and Smooth.*Settings → Integrations.*artist field for all Windows media widgets/
    : /текущую строку песни в Discord и Smooth.*Настройки → Интеграции.*поле исполнителя во всех медиавиджетах Windows/)
  assert.match(migration, english
    ? /Luma 3\.2\.3.*Settings → Storage → Check for updates/
    : /Luma 3\.2\.3.*Настройки → Хранилище → Проверить обновления/)
  assert.match(migration, english ? /noctlume.*run the MSI over your existing installation/ : /noctlume.*запустите MSI поверх прежней установки/)
  assert.match(migration, english ? /cannot update automatically/ : /не могут обновиться автоматически/)
  assert.match(await page.locator('.intro').innerText(), /Ctrl\+K/)
  assert.match(await page.locator('details').nth(1).textContent(), /Spotify, Apple Music, YouTube Music, VK/)
  assert.match(await page.locator('.intro').innerText(), english ? /files and Yandex Music/ : /файлах и Яндекс Музыке/)
  const uploads = await page.locator('details').nth(2).textContent()
  assert.doesNotMatch(await page.locator('body').textContent(), /в разработке|разрабатываемой версии|in development/i)
  if (english) assertEnglishCloudCopy(uploads)
  else assert.match(uploads, /Luma · Мои файлы/)
  assert.match(uploads, english ? /Private listening pauses/ : /Приватный режим приостанавливает/)
  assert.match(uploads, english ? /Existing playlists keep their names/ : /плейлисты сохраняют свои названия/)
  assert.equal(await page.locator('a[href$="FEATURES-320.md"]').getAttribute('href'), repo + '/blob/v' + version + '/docs/FEATURES-320.md')
  assert.equal(await page.locator('details code').textContent(), '%LOCALAPPDATA%\\Programs\\noctlume MSI\\noctlume.exe')
  assert.equal(await page.locator('.film-fallback a').getAttribute('href'), repo + '/releases/download/v' + mediaVersion + '/preview.mp4')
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
    assertEnglishCloudCopy(labels.join(' '))
  }
}

const browser = await chromium.launch({ channel: process.env.PLAYWRIGHT_BROWSERS_PATH ? undefined : 'chrome', headless: true, args: ['--mute-audio'] })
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
    [820, 1180],
    [768, 1024],
    [390, 844],
    [320, 640],
  ]) {
    await page.setViewportSize({ width, height })
    await page.goto(host)
    const video = page.locator('video')
    assert(await video.evaluate((v) => v.paused && !v.muted))
    await checkPage(page, width, 'ru')
    if (process.env.SITE_SHOTS) {
      await page.waitForTimeout(740)
      await page.screenshot({path:process.env.SITE_SHOTS + '/' + width + '.png'})
    }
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
    await page.locator('summary').nth(1).click()
    await page.locator('details').nth(1).locator('p').waitFor()
    await page.locator('.explore img').scrollIntoViewIfNeeded()
    await page.waitForFunction(() => document.querySelector('.explore img').naturalWidth > 0)
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width)
    if (process.env.SITE_SHOTS) await page.screenshot({path:process.env.SITE_SHOTS + '/info-' + width + '.png'})
    await page.evaluate(() => window.scrollTo(0,0))
    console.log('PASS', width, 'px, RU/EN, only MSI, guide, playback, decoded audio and pause on close')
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
  assert(await page.locator('.film-fallback').isHidden())
  await page.locator('video').dispatchEvent('error')
  assert.equal(await page.locator('.film-fallback').getAttribute('hidden'), null)
  assert.deepEqual(errors, [])
} finally {
  await browser.close()
}
