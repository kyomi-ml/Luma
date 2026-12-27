import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { silence } from '../cloud/test-helpers.mjs'
import { origin, serve } from './web-audio-fixture.mjs'

function installBridge(language) {
  const starts = [2, 1, 4, 2, 6, 3, 5]
  const now = new Date()
  const profile = JSON.parse(sessionStorage.getItem('profile') || 'null') || {
    settings: { language, sounds: false, updates: false, originals: false, autoplay: false, tray: false },
    files: [0, 1, 2].map((n) => ({
      id: 'local-' + n,
      file: 'sample-' + n,
      title: 'Sample ' + n,
      artist: 'Band ' + n,
      seconds: 33,
      genre: 'Jazz',
    })),
    journal: starts.flatMap((count, i) =>
      Array.from({ length: count }, (_, n) => ({
        at: +new Date(now.getFullYear(), now.getMonth(), now.getDate() - 6 + i),
        title: 'Test ' + n,
        artist: n % 3 === 0 ? 'Fixture' : 'Silver',
      })),
    ),
    // No other home sections should affect our scroll and display assertions.
    homeLayout: {
      order: ['sense', 'replay'],
      hidden: ['resume', 'wave', 'recent', 'repeat', 'files', 'chart'],
    },
  }
  const fixture = (window.fixture = {
    profile,
    reads: 0,
    fail: false,
    save() {
      sessionStorage.setItem('profile', JSON.stringify(profile))
    },
  })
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
            return structuredClone(profile)
          case 'storageWrite':
            Object.assign(profile, args[0].value)
            fixture.save()
            return
          case 'listenSummary':
            fixture.reads++
            if (fixture.fail) throw new Error('test failure')
            return { ms: 18 * 60000 }
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'chart':
            return []
          case 'device':
            return { id: '', name: 'Mock' }
          case 'cloud':
            return { connected: false, local: [], cached: [] }
          default:
            return null
        }
      },
    },
  }
}

async function check(browser, language) {
  const page = await browser.newPage({ viewport: { width: 1240, height: 840 }, serviceWorkers: 'block' })
  const en = language === 'en'
  const errors = []
  let audioRequests = 0
  try {
    page.setDefaultTimeout(10000)
    page.on('pageerror', (e) => errors.push(e.message))
    await page.route('**/*', serve)
    await page.routeWebSocket('**/*', (socket) => socket.close())
    const wav = silence(33 * 88200 + 44)
    await page.route(origin + '/files/*', (route) => {
      audioRequests++
      return route.fulfill({ contentType: 'audio/wav', body: wav })
    })
    await page.addInitScript(installBridge, language)
    await page.goto(origin)
    const sense = page.locator('.senseStrip')
    const replay = page.locator('.replayEntry')
    const button = (parent, name) => parent.getByRole('button', { name, exact: true })
    await replay.getByText('Silver', { exact: true }).waitFor()
    const days = replay.locator('.weekDays button')
    assert.equal(await days.count(), 7)
    assert.match(await replay.innerText(), en ? /18 min/ : /18 мин/)
    const refresh = button(replay, en ? 'Refresh Replay' : 'Обновить Replay')
    await page.evaluate(() => {
      window.fixture.fail = true
    })
    await refresh.click()
    await replay
      .getByRole('status')
      .getByText(en ? /Time unavailable/ : /Время недоступно/)
      .waitFor()
    assert.doesNotMatch(await replay.innerText(), /18 (?:min|мин)/)
    await page.evaluate(() => {
      window.fixture.fail = false
    })
    await refresh.click()
    await replay.getByText(en ? '18 min' : '18 мин', { exact: true }).waitFor()
    await days.last().press('Enter')
    await page.locator('.replay canvas[role=img]').waitFor()
    assert.equal(await page.locator('.replay select').first().inputValue(), 'Дата')
    assert.doesNotMatch(
      await page.locator('.replay canvas[role=img]').getAttribute('aria-label'),
      /Fixture|Silver/,
    )
    await page.keyboard.press('Escape')
    await replay.locator('.weekSummary').click()
    await page.locator('.replay canvas[role=img]').waitFor()
    assert.equal(await page.locator('.replay select').first().inputValue(), 'Неделя')
    await page.keyboard.press('Escape')
    await button(replay, en ? 'Open Replay' : 'Открыть Replay').click()
    await page.locator('.replay canvas[role=img]').waitFor()
    assert.equal(await page.locator('.replay select').first().inputValue(), 'Год')
    await page.keyboard.press('Escape')
    const build = async () => {
      await button(sense, en ? 'Open Sense' : 'Открыть Sense').click()
      const dialog = page.locator('.senseBody')
      await dialog.getByLabel(en ? 'Sense request' : 'Запрос Sense').fill('Jazz for 3 minutes')
      await button(dialog, en ? 'Build mix' : 'Собрать микс').click()
      await button(dialog, en ? 'Play mix' : 'Слушать микс').click()
      await page.locator('.centerPlayer .mainPlay[aria-label="' + (en ? 'Pause' : 'Пауза') + '"]').click()
    }
    await build()
    const ids = await page.evaluate(() => window.fixture.profile.settings.senseLast)
    assert.equal(ids.length, 3)
    assert.deepEqual(ids, await page.evaluate(() => window.fixture.profile.queue.map((track) => track.id)))
    assert.doesNotMatch(
      await page.evaluate(() => JSON.stringify(window.fixture.profile.settings)),
      /Jazz|Sample/,
    )
    await page.evaluate(() => {
      const fixture = window.fixture
      const first = fixture.profile.settings.senseLast[0]
      fixture.profile.files = fixture.profile.files.filter((track) => track.id !== first)
      fixture.save()
    })
    audioRequests = 0
    await page.reload()
    await sense.locator('.lastMix summary').press('Enter')
    assert.equal(await sense.locator('.lastMix li').count(), 2)
    assert.match(await sense.innerText(), en ? /Unavailable · 1/ : /Недоступно · 1/)
    if (en) {
      assert.doesNotMatch(await sense.innerText(), /[А-Яа-яЁё]/)
      assert.doesNotMatch(await replay.innerText(), /[А-Яа-яЁё]/)
    }
    for (const width of [1240, 900, 390, 320]) {
      await page.setViewportSize({ width, height: 840 })
      for (const panel of [sense, replay]) {
        assert(await panel.evaluate((n) => n.scrollWidth <= n.clientWidth + 1), 'Overflow at ' + width)
      }
    }
    assert.equal(audioRequests, 0)
    await button(sense, en ? 'Play again' : 'Слушать снова').click()
    await page.waitForFunction(() => window.fixture.profile.queue.length === 2)
    assert.deepEqual(await page.evaluate(() => window.fixture.profile.queue.map((t) => t.id)), ids.slice(1))
    await page.setViewportSize({ width: 1240, height: 840 })
    await page.evaluate(() => {
      window.fixture.profile.settings.privateMode = true
      window.fixture.save()
    })
    await page.reload()
    await sense.waitFor()
    assert.equal(await replay.count(), 0)
    assert.equal(await sense.locator('.lastMix').count(), 0)
    await build()
    assert.equal(await page.evaluate(() => window.fixture.reads), 0)
    assert.deepEqual(await page.evaluate(() => window.fixture.profile.settings.senseLast), ids)
    await page.evaluate(() => {
      const settings = window.fixture.profile.settings
      settings.privateMode = false
      settings.senseLast = ['local-unavailable']
      window.fixture.save()
    })
    await page.reload()
    await sense.locator('.lastMix summary').click()
    assert.equal(await sense.locator('.lastMix li').count(), 0)
    assert.equal(await button(sense, en ? 'Play again' : 'Слушать снова').count(), 0)
    await button(sense, en ? 'Forget last mix' : 'Убрать последний микс').click()
    await page.waitForFunction(() => window.fixture.profile.settings.senseLast === null)
    assert.equal(await sense.locator('.lastMix').count(), 0)
    assert.deepEqual(errors, [])
    console.log('PASS', language, 'weekly Replay, day, retry, Sense restore and private mode')
  } finally {
    await page.close()
  }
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
