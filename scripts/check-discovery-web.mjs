// Invoke after a local build. Network, Tauri and all audio data are synthetic.
import assert from 'node:assert/strict'
import { resolve } from 'node:path'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'

function install() {
  const song = (id) => ({
    id: String(id),
    artist: 'Fixture artist',
    title: 'Row ' + id,
    seconds: 33,
    artistId: '23',
  })
  const state = {
    volume: 0,
    queue: [song(1), song(2), song(1), song(3)],
    position: 2,
    shuffle: true,
    files: [41, 42].map((id) => ({ ...song(id), id: 'local-' + id, file: String(id) })),
    following: { 23: { title: 'Fixture artist', known: ['300'] } },
    settings: {
      motion: false,
      sounds: false,
      eco: true,
      updates: false,
      autoplay: false,
      solid: true,
      privateMode: location.search === '?private',
    },
    history: [song(25), song(25), song(25)].map((t) => ({ ...t, at: Date.now() - 15000 })),
  }
  const f = (window.fixture = {
    state,
    streams: [],
    pages: [],
    plays: [],
    halted: false,
    requestCount: 0,
    artistRequests: 0,
    newsWrites: 0,
  })
  if (location.search === '?duplicates' || location.search === '?clean') {
    const album = { id: '301', title: 'Album 301', artist: 'Fixture artist', kind: 'album' }
    state.following['23'].known.push(album.id)
    state.news = location.search === '?duplicates' ? [album, { ...album, id: 301 }] : [album]
  }
  if (['?collaboration', '?detach'].includes(location.search))
    state.following['24'] = { title: 'Second artist', known: ['300'] }
  if (['?releases', '?collaboration', '?detach'].includes(location.search)) {
    // Control the startup check from useExperience without a wall-clock race.
    const schedule = window.setTimeout
    window.setTimeout = (callback, delay, ...args) => {
      if (delay !== 14000) return schedule(callback, delay, ...args)
      window.setTimeout = schedule
      f.checkReleases = callback
      return 0
    }
  }
  const play = HTMLMediaElement.prototype.play
  HTMLMediaElement.prototype.play = function () {
    this.muted = true
    f.current = this
    f.plays.push(this)
    if (!f.main) f.main = this
    return play.call(this)
  }
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen() {} },
    core: {
      async invoke(method, { name, args }) {
        switch (name) {
          case 'init':
            return location.origin + '/fixture.wav?'
          case 'profileOpen':
            return { epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [] }
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite':
            if (Object.hasOwn(args[0].value, 'news')) f.newsWrites++
            if (Object.hasOwn(args[0].value, 'following')) f.followWritten = true
            Object.assign(state, structuredClone(args[0].value))
            return
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'chart':
            return [song(4), song(5)]
          case 'device':
            return { id: 'silent', name: 'Fixture device' }
          case 'artist':
            f.artistRequests++
            if (location.search === '?collaboration' && f.artistRequests === 2) throw Error('Offline')
            if (location.search === '?detach' && f.artistRequests === 1)
              await new Promise((ok) => { f.releaseArtist = ok })
            return {
              id: '23',
              kind: 'artist',
              title: 'Fixture artist',
              artists: [],
              tracks: [song(1)],
              albums: [300, 301].map((id) => ({
                title: 'Album ' + id,
                id: String(id),
                releaseDate: '2021-08-03',
              })),
            }
          case 'album':
            return {
              id: args[0],
              kind: 'album',
              artist: 'Fixture artist',
              title: 'Album ' + args[0],
              tracks: [song(1)],
            }
          case 'similar':
          case 'wave': {
            f.pages.push(args[0])
            if (f.halted) throw Error('Disconnected')
            const base = 100 * ++f.requestCount
            return Array.from({ length: 10 }, (_, i) => song(base + i))
          }
          case 'stream': {
            f.streams.push(args[0])
            if (f.blocked === args[0])
              await new Promise((resolve) => {
                f.release = resolve
              })
            if (f.halted) throw Error('Disconnected')
            return { url: location.origin + '/fixture.wav?stream=' + args[0], tag: 'Synthetic' }
          }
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
  args: ['--disable-background-networking', '--mute-audio'],
})
try {
  const page = await browser.newPage({ viewport: { width: 1100, height: 760 }, serviceWorkers: 'block' })
  page.setDefaultTimeout(7500)
  const errors = []
  page.on('pageerror', (e) => errors.push(e.message))
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.addInitScript(install)
  const run = (fn) => page.evaluate(fn)
  const launch = page.locator('.discoverLaunch')
  const card = page.locator('.discoveryCard')
  const track = card.locator('.discoveryMain > strong')
  const toggle = page.locator('footer .mainPlay')
  const seek = page.locator('footer .waveSeek input')
  const button = (name) => card.getByRole('button', { name, exact: true })
  const playing = () =>
    page.waitForFunction(() => fixture.current && !fixture.current.paused && fixture.current.readyState >= 3)
  async function checkLayout(width) {
    await page.setViewportSize({ width, height: 730 })
    await page.waitForTimeout(120)
    const clipped = await card.evaluate((element) => {
      const bounds = element.getBoundingClientRect()
      return [...element.querySelectorAll('button')]
        .filter((button) => {
          const row = button.getBoundingClientRect()
          return (
            row.top < bounds.top ||
            row.left < bounds.left ||
            row.right > bounds.right ||
            row.bottom > bounds.bottom
          )
        })
        .map((button) => button.title || button.textContent)
    })
    assert.deepEqual(clipped, [], 'controls fit ' + width)
    if (process.env.NOCTLUME_TEST_SHOTS === '1')
      await page
        .locator('.discovery')
        .screenshot({ path: resolve(import.meta.dirname, '../.cache/queue-test/card-' + width + '.png') })
  }
  await page.goto(origin)
  await launch.waitFor()
  await toggle.click()
  await playing()
  await seek.fill('14')
  await page.waitForFunction(() => fixture.main.currentTime >= 14)
  assert.equal(await run(() => fixture.pages.length), 0)
  const before = await run(() => fixture.state.queueOrder)
  await launch.click()
  await page.waitForFunction(() => fixture.current !== fixture.main && fixture.current?.currentTime >= 10)
  await playing()
  assert.equal(await track.textContent(), 'Row 100')
  assert(await run(() => fixture.main.paused && fixture.current.currentTime < 13))
  const saved = await run(() => fixture.main.currentTime)
  await button('Слушать с начала').click()
  await page.waitForFunction(() => fixture.current.currentTime < 2 && !fixture.current.paused)
  await card.hover()
  await page.mouse.wheel(0, 60)
  await page.mouse.wheel(0, 51)
  await page.mouse.wheel(0, 11)
  await page.waitForFunction(() => fixture.streams.at(-1) === '101')
  assert.equal(await track.textContent(), 'Row 101')
  await card.press('ArrowLeft')
  await page.waitForFunction(() => fixture.streams.at(-1) === '100')
  await button('Следующая карточка').click()
  await page.waitForFunction(() => fixture.streams.at(-1) === '101')
  await button('Меньше такого').click()
  assert.equal(await track.textContent(), 'Row 102')
  await page.locator('.discoveryNotice button').click()
  assert.equal(await track.textContent(), 'Row 101')
  await button('Выйти из открытий').click()
  await page.waitForFunction(() => !fixture.main.paused)
  assert.equal(await run(() => fixture.main.currentTime >= 14), true)
  assert(Math.abs((await run(() => fixture.main.currentTime)) - saved) < 0.8)
  assert.deepEqual(await run(() => fixture.state.queueOrder), before)
  assert.equal(await run(() => fixture.state.history.length), 4)
  console.log('PASS explicit start, seek, one gesture/one card, hide/undo, shuffle order and playback return')

  await toggle.click()
  await page.waitForFunction(() => fixture.main.paused)
  await run(() => {
    fixture.blocked = '200'
  })
  await launch.click()
  await page.waitForFunction(() => fixture.release !== undefined)
  await card.press('Escape')
  await launch.waitFor()
  await run(() => {
    fixture.release()
    fixture.blocked = null
  })
  await page.waitForTimeout(300)
  assert.equal(await run(() => fixture.plays.every((media) => media.paused)), true)
  await run(() => {
    fixture.halted = true
  })
  await launch.click()
  await page.locator('.discoveryNotice').getByText('Повторить').click()
  await page.locator('.discoveryNotice').getByText('Попробовать мои файлы').click()
  await page.waitForFunction(() => fixture.current.src.includes('?files/') && !fixture.current.paused)
  const count = await run(() => fixture.pages.length)
  await button('Настроить открытия').click()
  await page.locator('.discoveryFields select').nth(1).selectOption('3')
  await page.waitForFunction(() => fixture.state.settings.discovery?.minutes === 3)
  await button('Выйти из открытий').click()
  await launch.click()
  await page.waitForFunction(() => fixture.current.src.includes('?files/') && !fixture.current.paused)
  assert.equal(await run(() => fixture.pages.length), count)
  await button('В очередь').click()
  await page.waitForFunction(() => fixture.state.queue.length === 5)
  await button('Выйти из открытий').click()
  assert.equal(await run(() => fixture.plays.every((media) => media.paused)), true)
  console.log('PASS late stream after exit, paused return, outage, retry, offline files and separate filters')

  await page.locator('.releaseFeed').getByText('Проверить').click()
  await page.locator('.releaseEntry').getByText('Album 301').waitFor()
  assert.equal(await page.locator('.releaseEntry').count(), 1)
  assert.match(await page.locator('.releaseEntry').textContent(), /2021/)
  await page.locator('.releaseEntry .icon').click()
  await page.locator('.releaseFeed').getByText('Проверить').click()
  await page.waitForFunction(() => fixture.state.following['23'].known.includes('301'))
  assert.equal(await page.locator('.releaseEntry').count(), 0)
  await page.goto(origin)
  await launch.click()
  await track.waitFor()
  await button('Настроить открытия').click()
  const seed = page.locator('.discoveryFields select').nth(2)
  await seed.selectOption('0')
  await page.locator('.discoverySeed').first().waitFor()
  await seed.selectOption('1')
  await page.waitForFunction(() => document.querySelectorAll('.discoverySeed').length === 2)
  await track.waitFor()
  await checkLayout(1280)
  await checkLayout(880)
  await checkLayout(520)
  await checkLayout(380)
  await page.setViewportSize({ width: 1100, height: 760 })
  await page.locator('.discoverySeed').first().click()
  await page.waitForFunction(() => document.querySelectorAll('.discoverySeed').length === 1)
  await track.waitFor()
  await page.locator('.discoveryFields').getByText('Добавить радио следующим').click()
  await launch.waitFor()
  await page.waitForFunction(() => fixture.state.queue.length > 4)
  const position = await run(() => fixture.state.position)
  assert.equal(position, 2)
  assert.equal(await run(() => fixture.state.queue[3].suggestion), 'wave')
  await launch.click()
  await playing()
  await toggle.click()
  await launch.waitFor()
  await playing()
  assert.equal(await run(() => new Set(fixture.plays.filter((t) => !t.paused)).size), 1)
  await page.locator('nav [aria-label="История"]').first().click()
  await page.locator('.historyFinds summary').click()
  await page.locator('.historyFinds').getByText('Row 25').waitFor()
  console.log('PASS multi-seed replace, four widths, insert radio, transport takeover and history finds')
  await page.goto(origin + '/?private')
  await launch.click()
  await track.waitFor()
  await button('Меньше такого').click()
  await button('Настроить открытия').click()
  await page.locator('.discoveryFields select').nth(1).selectOption('3')
  await button('Выйти из открытий').click()
  assert.equal(await run(() => fixture.state.settings.discovery), undefined)
  assert.equal(await run(() => fixture.state.history.length), 3)
  assert.deepEqual(errors, [])
  console.log('PASS dated release, individual dismissal and private discovery')

  await page.goto(origin + '/?releases')
  await page.waitForFunction(() => typeof fixture.checkReleases === 'function')
  const check = page.locator('.releaseFeed').getByText('Проверить')
  const pendingRequests = await check.evaluate(async (button) => {
    const pending = fixture.checkReleases()
    button.click() // While the artist request is in flight.
    const requests = fixture.artistRequests
    await pending
    button.click() // After it resolves, before React commits the new release.
    return requests
  })
  assert.equal(pendingRequests, 1)
  await page.locator('.releaseEntry').getByText('Album 301').waitFor()
  assert.equal(await page.locator('.releaseEntry').count(), 1)
  await page.waitForFunction(
    () => fixture.state.news?.length && fixture.state.following['23'].known.includes('301'),
  )
  assert.deepEqual(await run(() => fixture.state.news.map((album) => album.id)), ['301'])
  assert.deepEqual(errors, [])
  console.log('PASS startup and manual checks publish and persist one release')

  for (const [profile, writes] of Object.entries({ duplicates: 1, clean: 0 })) {
    await page.goto(origin + '/?' + profile)
    await page.locator('.releaseEntry').getByText('Album 301').waitFor()
    assert.equal(await page.locator('.releaseEntry').count(), 1)
    await page.waitForFunction(() => fixture.state.news.length === 1)
    assert.equal(await run(() => fixture.newsWrites), writes, profile)
    await check.click()
    await page.waitForFunction(() => fixture.followWritten)
    assert.deepEqual(await run(() => fixture.state.news.map((album) => album.id)), ['301'])
    assert.equal(await run(() => fixture.newsWrites), writes, profile)
  }
  assert.deepEqual(errors, [])
  console.log('PASS saved release duplicates repaired once and clean feeds left untouched')
  await page.goto(origin + '/?collaboration')
  await page.waitForFunction(() => typeof fixture.checkReleases === 'function')
  await run(() => fixture.checkReleases())
  await page.locator('.releaseEntry .icon').click()
  await page.waitForFunction(() => fixture.state.news.length === 0)
  await run(() => fixture.checkReleases())
  await page.waitForFunction(() => fixture.state.following['24'].known.includes('301'))
  assert.equal(await page.locator('.releaseEntry').count(), 0)
  assert.equal(await run(() => fixture.state.news.length), 0)
  await page.goto(origin + '/?detach')
  await page.waitForFunction(() => typeof fixture.checkReleases === 'function')
  await run(async () => {
    const pending = fixture.checkReleases()
    window.dispatchEvent(new Event('media-detach'))
    fixture.releaseArtist()
    await pending
    await fixture.checkReleases()
  })
  assert.deepEqual(await run(() => [fixture.artistRequests, fixture.newsWrites, !!fixture.followWritten]), [1, 0, false])
  assert.deepEqual(errors, [])
  console.log('PASS dismissed collaborations stay hidden and profile switches stop pending checks')
} finally {
  await browser.close()
}
