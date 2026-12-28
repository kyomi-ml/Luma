import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'

// The bridge accepts in-memory PNG bytes. Never grant clipboard, file system
// or network access to this test. No native document dialog is involved.
function installBridge(language) {
  const d = new Date()
  const day = (n, month = -1) => +new Date(d.getFullYear(), d.getMonth() + month, n, 2)
  const saved = () => sessionStorage.setItem('test-replay', JSON.stringify(profile))
  const profile = JSON.parse(sessionStorage.getItem('test-replay') || 'null') || {
    settings: { language, sounds: false, updates: false, originals: false, motion: false },
    homeLayout: { order: ['replay'], hidden: ['resume', 'wave', 'recent', 'repeat', 'files', 'chart', 'sense'] },
    journal: [
      { title: 'This month', artist: 'New', at: Date.now() - 10, eventId: 'n' },
      { title: 'Station', artist: 'Private Artist', at: day(7), eventId: 'a' },
      { title: 'Station', artist: 'Private Artist', at: day(6), eventId: 'b' },
      { title: '=Danger', artist: 'A=B', at: day(5), eventId: 'c' },
      { title: 'Private song', artist: 'Measured', at: day(4), eventId: 'd' },
      { title: 'Previous', artist: 'Previous', at: day(3, -2), eventId: 'e' },
    ],
  }
  window.fixture = { profile, saved, copies: 0, reject: false, documents: [], readings: [] }
  const fixture = window.fixture
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen() {} },
    core: {
      async invoke(method, payload) {
        if (method === 'copy_replay') {
          fixture.copies++
          if (fixture.copies === 1) return false
          fixture.copy = Uint8Array.from(payload)
          return true
        }
        if (method === 'export_replay') {
          fixture.png = Uint8Array.from(payload)
          return true
        }
        const { name, args } = payload
        switch (name) {
          case 'init': return location.origin + '/'
          case 'profileOpen':
            return { epoch: 19, name: 'Test', unowned: [], groups: {}, shared: [], people: [] }
          case 'storageRead': return structuredClone(profile)
          case 'storageWrite':
            Object.assign(profile, args[0].value)
            saved()
            return
          case 'chart': return []
          case 'versions': return { tracks: {}, albums: {}, count: 0 }
          case 'device': return { id: 'mock', name: 'Mock' }
          case 'cloud': return { connected: false, local: [], cached: [] }
          case 'saveDocument':
            fixture.documents.push(args[0])
            return true
          case 'listenSummary': {
            if (!args[0].events) return { ms: 123000 }
            fixture.readings.push(args[0])
            if (fixture.reject) throw Error('Unavailable')
            const { from, to } = args[0]
            const events = profile.journal.filter((x) => x.at >= from && x.at < to)
              .map((x) => ({ id: x.eventId, at: x.at, ms: x.eventId === 'd' ? 401000 : 10000 }))
            return { ms: events.reduce((n, evt) => n + evt.ms, 0), previous: { ms: 124000 }, events }
          }
          default: return null
        }
      },
    },
  }
}

async function check(browser, language) {
  const page = await browser.newPage({ viewport: { width: 1120, height: 840 }, serviceWorkers: 'block' })
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  page.setDefaultTimeout(7500)
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.addInitScript(installBridge, language)
  const en = language === 'en'
  const t = (ru, english) => en ? english : ru
  const link = page.locator('.replayMonthLink')
  const panel = page.getByRole('dialog', { name: 'Replay' })
  const button = (parent, name) => parent.getByRole('button', { name, exact: true })
  const canvas = panel.locator('canvas[role=img]')
  try {
    await page.goto(origin)
    await link.locator('button.link').click()
    await canvas.waitFor()
    const reading = await page.evaluate(() => window.fixture.readings.at(-1))
    assert.equal(reading.epoch, 19)
    assert.equal(reading.previous.to, reading.from)
    assert.equal(await panel.locator('select').first().inputValue(), 'Месяц')
    assert.doesNotMatch(await canvas.getAttribute('aria-label'), /Private|Danger|Station|Measured/)
    assert.equal(await panel.getByText('Private Artist').count(), 0)
    await page.waitForFunction(() => window.fixture.profile.settings.replayMonthSeen?.length === 7)
    const copy = button(panel, t('Скопировать картинку', 'Copy image'))
    await copy.click()
    await panel.getByText(/Не удалось скопировать|Could not copy/).waitFor()
    await button(panel, t('Сохранить PNG', 'Save PNG')).click()
    await page.waitForFunction(() => window.fixture.png?.length > 100)
    await copy.click()
    await panel.getByText(/Картинка скопирована|Image copied/).waitFor()
    const same = await page.evaluate(() => {
      const { png, copy } = window.fixture
      return png.length === copy.length && png.length < 2 * 1024 * 1024 &&
        png.every((v, i) => copy[i] === v) && png[0] === 137 && png[1] === 80
    })
    assert(same)
    const details = panel.locator('.replayDetail')
    await details.nth(0).locator(':scope > summary').click()
    await panel.locator('.replayHours summary').click()
    assert.equal(await panel.locator('.replayHours li').count(), 24)
    assert.equal(await panel.locator('.replayHours tbody tr').count(), 24)
    assert.equal(await panel.locator('.replayCompare tbody tr').nth(1).locator('td').first().innerText(), '4')
    const rankings = details.nth(1)
    await rankings.locator('summary').click()
    await rankings.locator('.replayRanks').waitFor()
    assert.match(await rankings.locator('.replayRanks li').first().innerText(), /Private Artist/)
    await rankings.locator('select').nth(1).selectOption('ms')
    assert.match(await rankings.locator('.replayRanks li').first().innerText(), /Measured/)
    await rankings.locator('select').first().selectOption('tracks')
    assert.match(await rankings.locator('.replayRanks li').first().innerText(), /Private song/)
    const table = details.nth(2)
    await table.locator('summary').click()
    const csv = button(table, t('Сохранить CSV', 'Save CSV'))
    await csv.click()
    await page.waitForFunction(() => window.fixture.documents.length === 1)
    const doc = await page.evaluate(() => window.fixture.documents[0])
    assert.equal(doc.kind, 'stats')
    assert.doesNotMatch(doc.text, /Private|Station|Danger|Measured/)
    await table.getByRole('switch').check()
    await table.getByText(/формулы заменены|formulas are replaced/).waitFor()
    await csv.click()
    await page.waitForFunction(() => window.fixture.documents.length === 2)
    const exported = await page.evaluate(() => window.fixture.documents[1].text)
    assert.match(exported, /Private song/)
    assert.doesNotMatch(exported, /Danger|This month/)
    assert.doesNotMatch(await canvas.getAttribute('aria-label'), /Private|Danger|Station|Measured/)
    if (en) assert.doesNotMatch(await panel.innerText(), /[А-Яа-яЁё]/)
    for (const width of [840, 420, 320]) {
      await page.setViewportSize({ width, height: 840 })
      const overflow = await panel.locator('.replay, .replayDetail, .replayTools').evaluateAll((nodes) =>
        nodes.filter((n) => n.scrollWidth > n.clientWidth + 2).map((n) => [n.className, n.clientWidth, n.scrollWidth]))
      assert.deepEqual(overflow, [], JSON.stringify({ width, overflow }))
    }
    await page.setViewportSize({ width: 1120, height: 840 })
    await page.evaluate(() => { window.fixture.reject = true })
    await panel.getByLabel(t('Период Replay', 'Replay period')).selectOption('Всё')
    await panel.getByText(/Время воспроизведения недоступно|Listening time unavailable/).waitFor()
    await page.keyboard.press('Escape')
    await panel.waitFor({ state: 'hidden' })
    assert.equal(await link.count(), 0)
    await page.reload()
    await page.locator('.replayEntry').waitFor()
    assert.equal(await link.count(), 0)
    await page.evaluate(() => {
      const { profile, saved } = window.fixture
      delete profile.settings.replayMonthSeen
      delete profile.settings.replayMonthShown
      saved()
    })
    await page.reload()
    await link.scrollIntoViewIfNeeded()
    await page.waitForFunction(() => window.fixture.profile.settings.replayMonthShown?.length === 7)
    await page.reload()
    await page.locator('.replayEntry').waitFor()
    assert.equal(await link.count(), 0)
    await page.evaluate(() => {
      const { profile, saved } = window.fixture
      delete profile.settings.replayMonthShown
      profile.settings.privateMode = true
      saved()
    })
    await page.reload()
    await page.locator('.homeView').waitFor()
    assert.equal(await page.locator('.replayEntry').count(), 0)
    assert.equal(await page.evaluate(() => window.fixture.profile.settings.replayMonthShown), undefined)
    assert.deepEqual(errors, [])
    console.log('PASS', language, 'monthly link, periods, hourly comparison, rankings, PNG mock copy/retry, CSV and privacy')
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
