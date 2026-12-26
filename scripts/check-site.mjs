import { chromium } from 'playwright-core'
import { createServer } from 'node:http'
import { once } from 'node:events'
import { createReadStream, statSync } from 'node:fs'
import assert from 'node:assert/strict'

const assets = new Map([
  ['/', ['cloud/site/index.html', 'text/html; charset=utf-8']],
  ['/player.js', ['cloud/site/player.js', 'text/javascript; charset=utf-8']],
  ['/icon.png', ['public/icon.png', 'image/png']],
  ['/home.png', ['docs/media/home.png', 'image/png']],
  ['/hero.png', ['docs/media/hero.png', 'image/png']],
  ['/preview.mp4', ['docs/media/preview.mp4', 'video/mp4']],
])
const server = createServer((req, res) => {
  const route = req.url.split('?')[0]
  if (!assets.has(route)) {
    res.writeHead(404)
    res.end()
    return
  }
  const [path, type] = assets.get(route)
  const size = statSync(path).size
  const range = req.headers.range?.match(/^bytes=(\d+)-(\d*)$/)
  const start = range ? Number(range[1]) : 0
  const end = Math.min(size - 1, range?.[2] ? +range[2] : size - 1)
  if (start > end) {
    res.writeHead(416)
    res.end()
    return
  }
  res.writeHead(range ? 206 : 200, {
    'Content-Type': type,
    'Content-Length': end - start + 1,
    'Accept-Ranges': 'bytes',
    'Content-Security-Policy':
      "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self'; media-src 'self'; frame-ancestors 'none'",
    ...(range ? { 'Content-Range': 'bytes ' + start + '-' + end + '/' + size } : {}),
  })
  const stream = createReadStream(path, { start, end })
  res.once('close', () => stream.destroy())
  stream.pipe(res)
})
let host = 'https://music.yukihoshi.online'
if (!process.argv.includes('--live')) {
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  host = 'http://127.0.0.1:' + server.address().port
}
const browser = await chromium.launch({ channel: 'chrome', headless: true, args: ['--mute-audio'] })
try {
  const page = await browser.newPage()
  const errors = []
  page.setDefaultTimeout(15000)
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
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width)
    assert.equal(await page.locator('.window img').evaluate((img) => img.naturalWidth), 1330)
    assert((await page.locator('.primary').getAttribute('href')).endsWith('/noctlume-1.0.0-Portable.exe'))
    await page.getByRole('button', { name: 'Смотреть обзор' }).click()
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
    else await page.getByRole('button', { name: 'Закрыть обзор' }).click()
    await page.locator('#film').waitFor({ state: 'hidden' })
    assert(await video.evaluate((v) => v.paused))
    console.log('PASS', width, 'px, visual layout + one-click playback + decoded audio + pause on close')
  }
  assert.deepEqual(errors, [])
} finally {
  await browser.close()
  if (server.listening) server.close()
}
