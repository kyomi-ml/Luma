// Run after npm run build. A fresh Playwright context serves dist and a seekable
// silent WAV from memory. No native host, cloud account or listening port.
import assert from 'node:assert/strict'
import { access } from 'node:fs/promises'
import { resolve } from 'node:path'
import { chromium } from 'playwright-core'
import { root, origin, serve } from './web-audio-fixture.mjs'
import { assertEnglishCloudCopy } from './check-cloud-copy.mjs'

function installBridge(language) {
  const account = { uid: '123', name: 'Test' }
  const profile = { epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [], account }
  const deviceId = 'a'.repeat(32)
  const track = { id: '21', artist: 'Fixture', title: 'Remote', seconds: 33 }
  const state = {
    settings: { language, sounds: false, updates: false, resume: true, tray: false, originals: false },
    queue: [{ id: 'prev', title: 'Local', artist: 'Test', seconds: 42 }],
    position: 0,
    resume: { id: 'prev', time: 4 },
  }
  const fixture = (window.fixture = {
    state,
    enabled: false,
    revision: 1,
    time: 8,
    streams: [],
    writes: [],
    backups: [],
    failBackup: false,
  })
  const snapshot = () => ({
    revision: fixture.revision,
    data: { playlists: [], queue: [track, track], position: 1, time: fixture.time },
  })
  function cloud(request) {
    switch (request.op) {
      case 'status':
        return {
          connected: true,
          deviceId,
          playlistEnabled: false,
          queueEnabled: fixture.enabled,
          cached: [],
          local: [],
        }
      case 'info':
        return { deviceId, devices: [], account }
      case 'files':
        return { files: [] }
      case 'copies':
        return { backups: [] }
      case 'state':
        if (request.confirmQueue === fixture.revision) fixture.confirmed = request.confirmQueue
        return snapshot()
      case 'owned':
        return []
      case 'save':
        fixture.manual = request.data
        return { revision: ++fixture.revision, data: fixture.manual }
      case 'queueConsent':
        fixture.enabled = request.enabled
        return { enabled: fixture.enabled }
      case 'syncQueue':
        if (fixture.failSync) throw Error('Synthetic send failed')
        fixture.time = state.resume?.time
        fixture.writes.push({ ...request, position: state.position, time: fixture.time })
        fixture.revision++
        return { status: 'sent', snapshot: snapshot() }
      case 'cancel':
        return
      default:
        throw Error('Unexpected cloud operation ' + request.op)
    }
  }
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen() {} },
    core: {
      async invoke(method, { name, args }) {
        switch (name) {
          case 'init':
            return location.origin + '/'
          case 'profileOpen':
            return profile
          case 'account':
            return account
          case 'playlists':
            return { items: [] }
          case 'chart':
          case 'favorites':
            return []
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite':
            Object.assign(state, args[0].value)
            return
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'device':
            return { id: '', name: 'Test' }
          case 'stream':
            fixture.streams.push(args[0])
            return { url: location.origin + '/fixture.wav', tag: 'Wave' }
          case 'backupCreate':
            if (fixture.failBackup) throw Error('No space')
            fixture.backups.push(structuredClone(state.queue))
            return true
          case 'cloud':
            return cloud(args[0].request)
          default:
            return null
        }
      },
    },
  }
}

async function check(browser, language, seekTrial = false) {
  const en = language === 'en'
  const context = await browser.newContext({
    viewport: { width: en ? 980 : 1330, height: 820 },
    serviceWorkers: 'block',
  })
  const errors = []
  try {
    await context.route('**/*', serve)
    await context.routeWebSocket('**/*', (socket) => socket.close())
    await context.addInitScript(installBridge, language)
    const page = await context.newPage()
    page.setDefaultTimeout(20000)
    page.on('pageerror', (error) => errors.push(error.message))
    await page.goto(origin)
    const button = (parent, name) => parent.getByRole('button', { name, exact: true })
    await button(page.locator('aside'), en ? 'Settings' : 'Настройки').click()
    await button(page.locator('.prefsNav nav'), en ? 'Account' : 'Аккаунт').click()
    const cloud = page.locator('.personalCloud')
    const sync = cloud.getByRole('switch', {
      name: en
        ? 'Sync the queue and playback position from this PC'
        : 'Передавать очередь и позицию с этого ПК',
    })
    assert.equal(await sync.isChecked(), false)
    const manual = cloud.locator('details').filter({ hasText: en ? 'Playlists and queue' : 'Плейлисты и очередь' })
    await manual.locator('summary').click()
    await button(manual, en ? 'Upload playlists and queue' : 'Отправить списки и очередь').click()
    await button(manual, en ? 'Confirm' : 'Подтвердить').click()
    await page.waitForFunction(() => window.fixture.manual)
    const published = await page.evaluate(() => window.fixture.manual)
    assert.equal(published.queue[published.position].id, 'prev')
    assert.equal(published.time, 4, 'Publish must preserve the saved position before the first Play')
    await manual.locator('summary').click()
    await sync.click()
    await page.waitForFunction(() => window.fixture.enabled)
    const panel = cloud.locator('.queueOffer')
    await panel.waitFor()
    if (en) assertEnglishCloudCopy(await cloud.innerText())
    assert.match(await panel.innerText(), /Remote/)
    assert.match(await panel.innerText(), /0:08/)
    assert.match(await panel.innerText(), en ? /2 of 2/ : /2 из 2/)
    const confirm = async () => {
      await button(panel, en ? 'Resume queue' : 'Продолжить очередь').click()
      const { state, streams, writes } = await page.evaluate(() => window.fixture)
      assert.equal(state.queue[0].id, 'prev')
      assert.deepEqual(streams, [])
      assert.deepEqual(writes, [])
      await button(panel, en ? 'Confirm' : 'Подтвердить').click()
    }
    await page.evaluate(() => {
      window.fixture.failBackup = true
    })
    await confirm()
    await cloud.getByText(/No space/).waitFor()
    await page.evaluate(() => {
      window.fixture.failBackup = false
      window.fixture.revision++
    })
    await confirm()
    await cloud.getByText(en ? /The cloud queue has been updated/ : /Очередь в облаке обновилась/).waitFor()
    await confirm()
    await page.waitForFunction(() => window.fixture.writes.length > 0)
    const { backups, streams, writes, confirmed } = await page.evaluate(() => window.fixture)
    assert.deepEqual(
      backups.map((queue) => queue[0].id),
      ['prev', 'prev'],
    )
    assert.deepEqual(streams, ['21'])
    assert.equal(writes.length, 1)
    assert.equal(writes[0].deviceId, 'a'.repeat(32))
    assert.equal(confirmed, 3)
    assert.equal(writes[0].adopt, confirmed)
    assert.equal(writes[0].position, 1)
    assert(writes[0].time >= 8 && writes[0].time < 33, 'The track must resume at the saved seek point')
    const success = cloud.getByText(en ? /Playback position saved to the cloud/ : /Позиция сохранена в облаке/)
    await success.waitFor()
    if (seekTrial) {
      const progress = page.locator('.centerPlayer .waveSeek input')
      for (const second of [4, 17, 7]) {
        await progress.evaluate((slider, value) => {
          Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(slider, String(value))
          slider.dispatchEvent(new Event('input', { bubbles: true }))
        }, second)
        assert.equal(await success.isVisible(), false, 'A playing seek must invalidate the previous acknowledgement')
      }
      assert.equal(await page.evaluate(() => window.fixture.writes.length), 1)
      await success.waitFor()
      const sent = await page.evaluate(() => window.fixture.writes)
      assert.equal(sent.length, 2, 'One write for a burst of seeks')
      assert.equal(sent[1].position, 1)
      assert(sent[1].time >= 7 && sent[1].time < 17, 'Publish from the last seek, including ordinary playback progress')
      assert.deepEqual(errors, [])
      console.log('PASS playing seeks invalidate immediately and debounce into one fresh cloud checkpoint')
      return
    }
    await page.evaluate(() => {
      window.fixture.failSync = true
      // Capture the first DOM commit. Checking only after the click can miss
      // an outdated acknowledgement cleared by a later passive effect.
      const control = document.querySelector('.centerPlayer .mainPlay')
      const cloud = document.querySelector('.personalCloud')
      const observer = new MutationObserver(() => {
        window.fixture.stalePause = /Позиция сохранена в облаке|Playback position saved to the cloud/.test(cloud.textContent)
        observer.disconnect()
      })
      observer.observe(control, { attributes: true, attributeFilter: ['aria-label'] })
    })
    await button(page.locator('.centerPlayer'), en ? 'Pause' : 'Пауза').click()
    assert.equal(await page.evaluate(() => window.fixture.stalePause), false, 'First pause commit must clear the old acknowledgement')
    assert.equal(await success.isVisible(), false, 'An earlier success must not confirm a pending pause')
    await cloud.getByText('Synthetic send failed').waitFor()
    assert.equal(await success.isVisible(), false)
    await page.evaluate(() => { window.fixture.failSync = false })
    await button(cloud, en ? 'Retry' : 'Повторить').click()
    await page.waitForFunction(() => window.fixture.writes.length === 2)
    const paused = await page.evaluate(() => window.fixture.writes[1])
    assert.equal(paused.adopt, undefined)
    assert.equal(paused.position, 1)
    assert(paused.time >= writes[0].time)
    await success.waitFor()
    const { history, journal, counts, listening } = await page.evaluate(() => window.fixture.state)
    assert.equal(history[0].id, '21')
    assert.equal(journal[0].title, 'Remote')
    assert.equal(counts.played, 1)
    assert(Object.values(listening).some((v) => v.track === '21' && v.played > 0))
    const privacy = page.getByRole('switch', { name: en ? 'Private listening' : 'Приватное прослушивание' })
    await privacy.click()
    await panel.waitFor({ state: 'hidden' })
    // The active track remains private even after the global switch is off.
    await privacy.click()
    await cloud
      .getByText(en ? /start a track outside private mode/ : /запустите трек вне приватного режима/)
      .waitFor()
    assert.equal(await panel.isVisible(), false)
    assert.equal(await page.evaluate(() => window.fixture.writes.length), 2)
    await sync.click()
    await page.waitForFunction(() => !window.fixture.enabled)
    assert.equal(await sync.isChecked(), false)
    assert.deepEqual(errors, [])
    console.log(
      'PASS',
      language,
      'consent, private mode, backup failure, stale revision, duplicate, seek and pause',
      writes[0].time,
      paused.time,
    )
  } finally {
    await context.close()
  }
}

await access(resolve(root, 'index.html'))
const browser = await chromium.launch({
  ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
  headless: true,
  args: ['--mute-audio', '--disable-background-networking'],
})
try {
  for (const language of ['ru', 'en']) await check(browser, language)
  await check(browser, 'ru', true)
} finally {
  await browser.close()
}
