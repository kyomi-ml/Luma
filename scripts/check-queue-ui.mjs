// Real Web Audio and the bundled UI on an isolated local fixture. No account,
// network, native host or user files. The two identical songs occupy distinct slots.
import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'

function installBridge(language) {
  const account = { uid: '123', name: 'Test' }
  const profile = { epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [], account }
  const track = { id: 'local-21', file: 'wave', artist: 'Fixture', title: 'Local', seconds: 33 }
  const other = { ...track, id: 'local-22', file: 'other', title: 'Other' }
  const state = sessionStorage.checkpoint ? JSON.parse(sessionStorage.checkpoint) : {
    settings: {
      language, sounds: false, updates: false, resume: true, tray: false, motion: false,
      autoplay: false, originals: false, personalAuto: true, personalRemote: true,
      personalList: 'old', personalLists: ['old'], personalQuotaMiB: 512,
    },
    files: [track, other],
    queue: [track, other, track],
    position: 2,
    resume: { id: track.id, time: 8 },
    volume: 0,
  }
  const fixture = window.fixture = { state, backups: [], failBackup: true, changes: 0 }
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen() {} },
    core: {
      async invoke(method, { name, args }) {
        switch (name) {
          case 'init': return location.origin + '/'
          case 'profileOpen': return profile
          case 'account': return account
          case 'playlists': return { items: [] }
          case 'savedCopies':
          case 'ownedFiles':
          case 'chart':
          case 'favorites': return []
          case 'storageRead': return structuredClone(state)
          case 'storageWrite':
            if (args[0].epoch !== 1) throw Error('Wrong profile')
            if (Object.hasOwn(args[0].value, 'resume')) fixture.changes++
            Object.assign(state, structuredClone(args[0].value))
            return
          case 'versions': return { tracks: {}, albums: {}, count: 0 }
          case 'device': return { id: '', name: 'Test' }
          case 'backupList':
            return fixture.backups.map((copy) => ({
              id: 'local', createdAt: 1700000000000, lists: 0, queue: copy.queue.length, files: 2, bytes: 1024,
            }))
          case 'backupCreate':
            if (fixture.failBackup) throw Error('No space')
            fixture.backups.push(structuredClone(state))
            return true
          case 'stream':
          case 'cloud':
          case 'upload':
          case 'yandexFiles':
            sessionStorage.unexpected = name
            throw Error('Unexpected online operation ' + name)
          default: return null
        }
      },
    },
  }
}

async function check(browser, language) {
  const en = language === 'en'
  const page = await browser.newPage({
    viewport: { width: en ? 980 : 1330, height: 820 }, reducedMotion: 'reduce', serviceWorkers: 'block',
  })
  const errors = []
  try {
    await page.route('**/*', serve)
    await page.routeWebSocket('**/*', (socket) => socket.close())
    await page.addInitScript(installBridge, language)
    page.setDefaultTimeout(20000)
    page.on('pageerror', (error) => errors.push(error.message))
    const button = (parent, name) => parent.getByRole('button', { name, exact: true })
    const footer = page.locator('.centerPlayer')
    const play = button(footer, en ? 'Play' : 'Играть')
    const pause = button(footer, en ? 'Pause' : 'Пауза')
    const progress = footer.locator('.waveSeek input')
    const nav = page.locator('.prefsNav nav')
    const account = button(nav, en ? 'Account' : 'Аккаунт')
    const dialog = page.locator('dialog[open]')
    const seek = (second) => progress.evaluate((slider, value) => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(slider, String(value))
      slider.dispatchEvent(new Event('input', { bubbles: true }))
    }, second)
    const read = () => page.evaluate(() => window.fixture.state)
    await page.goto(origin)
    await play.waitFor()
    await button(page.locator('aside'), en ? 'Settings' : 'Настройки').click()
    await account.click()
    assert.equal(await page.locator('.personalCloud,.queueOffer,.circle').count(), 0)
    assert.doesNotMatch(await page.locator('.prefBody').innerText(), /облако Luma|Luma cloud|очередь в облаке|cloud queue/i)
    await button(nav, en ? 'Storage' : 'Хранилище').click()
    await button(page, en ? 'Backups' : 'Резервные копии').click()
    const create = button(dialog, en ? 'Create backup' : 'Создать копию')
    await create.click()
    await dialog.getByRole('alert').filter({ hasText: /No space/ }).waitFor()
    assert.equal(await page.evaluate(() => fixture.backups.length), 0)
    await page.evaluate(() => { fixture.failBackup = false })
    await create.click()
    await dialog.locator('.backupRow').waitFor()
    const [backup] = await page.evaluate(() => fixture.backups)
    assert.deepEqual(backup.queue.map((track) => track.id), ['local-21', 'local-22', 'local-21'])
    assert.equal(backup.position, 2)
    assert.deepEqual(backup.resume, { id: 'local-21', time: 8 })
    await page.keyboard.press('Escape')
    await dialog.waitFor({ state: 'hidden' })
    await play.click()
    await pause.waitFor()
    await page.waitForFunction(() => Number(document.querySelector('.waveSeek input')?.value) >= 8)
    assert.ok(Number(await progress.inputValue()) < 17)
    for (const second of [4, 17, 7]) await seek(second)
    await page.waitForFunction(() => fixture.state.resume?.time >= 7 && fixture.state.resume.time < 8)
    await pause.click()
    await play.waitFor()
    await page.waitForFunction(() => Object.values(fixture.state.listening || {}).some((row) =>
      row.track === 'local-21' && row.played > 0))
    const saved = await read()
    assert.equal(saved.position, 2)
    assert.equal(saved.resume.id, 'local-21')
    assert.ok(saved.resume.time >= 7 && saved.resume.time < 17)
    assert.equal(saved.history[0].id, 'local-21')
    assert.equal(saved.journal[0].title, 'Local')
    assert.equal(saved.counts.played, 1)
    await page.evaluate(() => { sessionStorage.checkpoint = JSON.stringify(fixture.state) })
    await page.reload()
    await play.waitFor()
    assert.equal((await read()).position, 2)
    assert.deepEqual((await read()).resume, saved.resume)
    await play.click()
    await pause.waitFor()
    await page.waitForFunction((time) => Number(document.querySelector('.waveSeek input')?.value) >= time - .1, saved.resume.time)
    await button(page.locator('aside'), en ? 'Settings' : 'Настройки').click()
    await account.click()
    const privacy = page.getByRole('switch', { name: en ? 'Private listening' : 'Приватное прослушивание' })
    await privacy.check()
    await page.waitForFunction(() => fixture.state.settings.privateMode === true)
    const before = await page.evaluate(() => fixture.changes)
    await seek(22)
    await privacy.uncheck()
    await page.waitForFunction(() => fixture.state.settings.privateMode === false)
    await pause.click()
    await play.waitFor()
    await page.evaluate(() => window.dispatchEvent(new Event('checkpoint')))
    assert.equal(await page.evaluate(() => fixture.changes), before, 'Current song stays private until a track change')
    assert.equal(await page.evaluate(() => sessionStorage.unexpected), undefined)
    assert.deepEqual(errors, [])
    console.log('PASS', language, 'local backup failure/retry, duplicate slot, seek, pause, reload, private playback and retired sync flags')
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
