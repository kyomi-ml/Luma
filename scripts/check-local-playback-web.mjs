// Run after npm run build. A synthetic Tauri backend supplies device events.
// Both playback sources use a muted, seekable WAV through the real Web Audio graph.
import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'

function installBridge() {
  const mode = location.search.slice(1)
  const local = { id: 'local-wave', file: 'wave', title: 'Local', artist: 'Fixture', seconds: 33 }
  if (mode === 'media' || mode === 'private') {
    local.titleFromFile = false
    local.cover = 'nm://app/files/art-' + 'a'.repeat(64)
  }
  const next = { id: '21', title: 'Web', artist: 'Fixture', seconds: 33 }
  if (mode === 'unknownLength') {
    local.seconds = 0
    delete next.seconds
  }
  const state = {
    volume: 0.7,
    queue: mode === 'last' ? [local] : [local, next],
    position: 0,
    files: [local],
    settings: {
      sounds: false,
      exclusive: true, // A saved setting from a previous release must not change playback.
      updates: false,
      originals: false,
      tray: false,
      pauseDisconnect: true,
      privateMode: mode === 'private',
      autoplay: false,
      lastSoundOutput: 'first',
      outputs: { known: '' },
      outputSound: { known: { volume: 0.82 } },
    },
  }
  let emit
  const fixture = (window.fixture = {
    state,
    device: 'first',
    streams: 0,
    retiredCalls: [],
    media: [],
    images: [],
    command(sequence, action, position, serial) {
      const current = this.media.at(-1)
      emit('media-control', { epoch: current.epoch, serial: serial ?? current.serial, sequence, action, position })
    },
    switchProfile() {
      sessionStorage.setItem('test-switch', 'pending')
      emit('account', { uid: 'new-test-profile' })
    },
    disconnect() {
      emit('service-down')
    },
    reconnect() {
      emit('service-ready', { base: location.origin + '/' })
    },
    changeDevice(id) {
      this.device = id
      navigator.mediaDevices.dispatchEvent(new Event('devicechange'))
    },
  })
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: {
      listen(_, callback) {
        emit = (event, data) => callback({ payload: { event, data } })
      },
    },
    core: {
      async invoke(method, { name, args }) {
        switch (name) {
          case 'init':
            return location.origin + '/'
          case 'profileOpen':
            return { epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [] }
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite':
            Object.assign(state, args[0].value)
            return
          case 'chart':
            return []
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'device':
            return { id: fixture.device, name: 'Mock stereo' }
          case 'mediaSync':
            fixture.media.push(structuredClone(args[0]))
            if (sessionStorage.getItem('test-switch') === 'pending' && args[0].status === 'stopped')
              sessionStorage.setItem('test-switch', JSON.stringify(args[0]))
            return { smtc: true, active: args[0].status === 'playing' }
          case 'mediaArt':
            fixture.images.push(structuredClone(args[0]))
            return true
          case 'stream':
            fixture.streams++
            return { url: location.origin + '/fixture.wav', tag: 'Wave' }
          default:
            if (/^(direct|exclusive|pcm)/i.test(name)) fixture.retiredCalls.push(name)
            return null
        }
      },
    },
  }
}

async function start(page, mode = '') {
  await page.goto(origin + '/?' + mode)
  await page.locator('.homeView').waitFor()
  const button = (parent, name) => parent.getByRole('button', { name, exact: true })
  await button(page.locator('aside'), 'Настройки').click()
  await button(page.locator('.prefsNav nav'), 'Звук').click()
  await page.locator('.signalPath').waitFor()
  assert.equal(await page.getByText(/WASAPI/).count(), 0)
  await page.locator('.mainPlay').click()
  await page.locator('.mainPlay[aria-label="Пауза"]').waitFor()
  await page.locator('.signalPath').getByText('Микшер Windows', { exact: true }).waitFor()
  await page.waitForFunction(() => window.fixture.media.at(-1)?.status === 'playing')
  assert.deepEqual(await page.evaluate(() => window.fixture.retiredCalls), [])
}

async function switchMuted(page, output, paused) {
  await start(page)
  const volume = page.locator('footer input[aria-label="Громкость"]')
  const mute = page.locator('footer').getByRole('button', { name: 'Звук', exact: true })
  assert.equal(await volume.inputValue(), '0.7')
  if (paused) {
    await page.locator('.mainPlay').click()
    await page.locator('.mainPlay[aria-label="Играть"]').waitFor()
  }
  await mute.click()
  assert.equal(await volume.inputValue(), '0')
  await page.evaluate((id) => window.fixture.changeDevice(id), output)
  await page.waitForFunction((id) => window.fixture.state.settings.lastSoundOutput === id, output)
  assert.equal(await volume.inputValue(), '0', 'Device change must preserve mute')
  assert.equal(await page.locator('.mainPlay').getAttribute('aria-label'), 'Играть')
  await mute.click()
  assert.equal(await volume.inputValue(), output === 'known' ? '0.82' : '0.25')
}

async function skip(page, elapsed, expected, mode) {
  await start(page, mode)
  await page.evaluate(() => window.fixture.command(1, 'pause'))
  await page.waitForFunction(() => window.fixture.media.at(-1).status === 'paused')
  await page.evaluate((seconds) => window.fixture.command(2, 'seek', seconds), elapsed)
  await page.waitForFunction((seconds) => window.fixture.media.at(-1).position === seconds, elapsed)
  await page.locator('footer').getByRole('button', { name: 'Следующий', exact: true }).click()
  await page.waitForFunction(() => window.fixture.state.counts?.played === 2)
  const rows = await page.evaluate(() => window.fixture.state.journal.map((t) => [t.title, t.skipped, t.seconds]))
  assert.deepEqual(rows, [
    ['Web', false, 33],
    ['Local', expected, 33],
  ])
}

async function endWithoutSkip(page, mode) {
  await start(page, mode)
  if (mode === 'ended') {
    await page.evaluate(() => window.fixture.command(1, 'seek', 32.65))
    await page.waitForFunction(() => window.fixture.state.counts?.played === 2)
  } else {
    await page.locator('footer').getByRole('button', { name: 'Следующий', exact: true }).click()
    await page.getByText("Конец очереди", { exact: true }).waitFor()
    assert.equal(await page.locator(".mainPlay").getAttribute("aria-label"), "Пауза")
  }
  const journal = await page.evaluate(() => window.fixture.state.journal)
  assert.equal(journal.length, mode === 'ended' ? 2 : 1)
  assert.equal(journal.at(-1).skipped, false)
}

async function privateSkip(page) {
  await start(page, 'private')
  await page.locator('footer').getByRole('button', { name: 'Следующий', exact: true }).click()
  await page.waitForFunction(() => window.fixture.streams === 1)
  await page.locator('.mainPlay[aria-label="Пауза"]').waitFor()
  await page.locator('.mainPlay').click()
  await page.locator('.mainPlay[aria-label="Играть"]').waitFor()
  const state = await page.evaluate(() => window.fixture.state)
  for (const key of ['journal', 'history', 'listening', 'counts']) assert.equal(state[key], undefined)
  const hidden = await page.evaluate(() => ({ updates: window.fixture.media, images: window.fixture.images }))
  assert.ok(hidden.updates.length > 1 && hidden.updates.every(s => s.private && s.title === 'Luma'))
  assert.doesNotMatch(JSON.stringify(hidden), /Local|Web|Fixture|local-wave|nm:\/\/app/)
  assert.equal(hidden.images.length, 0)
}

async function mediaSession(page) {
  await start(page, 'media')
  await page.waitForFunction(() => window.fixture.images.length === 1)
  const first = await page.evaluate(() => ({ current: window.fixture.media.at(-1), art: window.fixture.images[0] }))
  assert.equal(first.current.title, 'Local')
  assert.equal(first.current.status, 'playing')
  assert.equal(first.current.duration, 33)
  assert.equal(first.current.serial, first.art.serial)
  assert.doesNotMatch(JSON.stringify(first.current), /local-wave|art-|nm:\/\/app/)
  const image = Buffer.from(first.art.png, 'base64')
  assert.equal(image.readUInt32BE(16), 256)
  assert.equal(image.readUInt32BE(20), 256)
  await page.evaluate(() => window.fixture.command(1, 'pause'))
  await page.waitForFunction(() => window.fixture.media.at(-1).status === 'paused')
  await page.evaluate(() => {
    window.fixture.command(2, 'seek', 3)
    window.fixture.command(2, 'seek', 6)
  })
  await page.waitForFunction(() => window.fixture.media.at(-1).position === 3)
  assert.equal(await page.evaluate(() => window.fixture.media.some(s => s.position === 6)), false)
  await page.evaluate(() => window.fixture.command(3, 'play'))
  await page.waitForFunction(() => window.fixture.media.at(-1).status === 'playing')
  await page.evaluate(() => window.fixture.command(4, 'next'))
  await page.waitForFunction(() => {
    const now = window.fixture.media.at(-1)
    return now.title === 'Web' && now.status === 'playing' && now.duration === 33
  })
  await page.evaluate(serial => {
    window.fixture.command(5, 'seek', 25, serial)
    window.fixture.command(6, 'toggle')
  }, first.current.serial)
  await page.waitForFunction(() => window.fixture.media.at(-1).status === 'paused')
  assert.ok(await page.evaluate(() => window.fixture.media.at(-1).position < 5))
  assert.equal(await page.evaluate(() => window.fixture.images.length), 1)
  await page.evaluate(() => window.fixture.command(7, 'play'))
  await page.waitForFunction(() => window.fixture.media.at(-1).status === 'playing')
  await page.evaluate(() => window.fixture.switchProfile())
  await page.waitForFunction(() => sessionStorage.getItem('test-switch')?.startsWith('{'))
  const closed = await page.evaluate(() => JSON.parse(sessionStorage.getItem('test-switch')))
  assert.equal(closed.private, true)
  assert.equal(closed.status, 'stopped')
  assert.doesNotMatch(JSON.stringify(closed), /Local|Web|Fixture|local-wave|nm:\/\/app/)
  console.log('PASS mock SMTC and thumbnail IPC, local / streaming handover, seek, stale controls and profile switch')
}

async function equalizer(page) {
  await start(page)
  const nav = page.locator('.prefsNav nav')
  await nav.getByRole('button', { name: 'Эквалайзер', exact: true }).click()
  const editor = page.locator('.parametricEQ')
  await editor.locator('summary').click()
  await editor.getByRole('button', { name: 'Добавить полосу' }).click()
  await editor.getByRole('slider').nth(1).press('End')
  await page.waitForFunction(() => window.fixture.state.eq?.peq[0].db === 12)
  await nav.getByRole('button', { name: 'Звук', exact: true }).click()
  const signal = page.locator('.signalPath')
  await signal.getByText(/PEQ × 1/).waitFor()
  assert.match(await signal.innerText(), /-12 дБ/)
  await page.locator('footer').getByRole('button', { name: 'Следующий', exact: true }).click()
  await page.waitForFunction(() => window.fixture.media.at(-1)?.title === 'Web' && window.fixture.media.at(-1).status === 'playing')
  await signal.getByText(/PEQ × 1/).waitFor()
  assert.match(await signal.innerText(), /-12 дБ/)
  console.log('PASS PEQ activates on local playback and stays active on the next stream')
}

async function reconnect(page) {
  await page.evaluate(() => window.fixture.disconnect())
  await page.locator('.mainPlay[aria-label="Играть"]').waitFor()
  await page.evaluate(() => window.fixture.reconnect())
  await page.waitForFunction(() => window.fixture.streams === 2)
  await page.locator('.mainPlay[aria-label="Пауза"]').waitFor()
  await page.locator('.mainPlay').click()
  await page.locator('.mainPlay[aria-label="Играть"]').waitFor()
  const state = await page.evaluate(() => window.fixture.state)
  assert.equal(state.counts.played, 2, 'Reconnecting the same Web Audio stream must not add another listen')
  assert.deepEqual(
    state.history.map((track) => track.title),
    ['Web', 'Local'],
  )
}

const browser = await chromium.launch({
  ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
  headless: true,
  args: ['--mute-audio', '--disable-background-networking'],
})
try {
  const page = await browser.newPage({ viewport: { width: 1330, height: 875 }, serviceWorkers: 'block' })
  page.setDefaultTimeout(12000)
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  await page.route('**/*', serve)
  await page.route(origin + '/files/art-' + 'a'.repeat(64), route => route.fulfill({
    contentType: 'image/svg+xml',
    body: '<svg xmlns="http://www.w3.org/2000/svg" width="60" height="80"><circle cx="30" cy="40" r="20" fill="silver"/></svg>',
  }))
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.addInitScript(installBridge)
  await switchMuted(page, 'new', false)
  await switchMuted(page, 'known', true)
  await skip(page, 29, true)
  await skip(page, 30, false)
  await reconnect(page)
  await skip(page, 30, false, 'unknownLength')
  await reconnect(page)
  console.log('PASS unknown journal durations resolved from local and streamed WAV playback without duplicate starts')
  await endWithoutSkip(page, 'ended')
  await endWithoutSkip(page, 'last')
  await privateSkip(page)
  await mediaSession(page)
  await equalizer(page)
  assert.deepEqual(errors, [])
  console.log('PASS Web Audio mute across device changes during playback and pause, explicit unmute')
  console.log('PASS Web Audio skip threshold, natural end, last track, private mode and Web Audio reconnect')
} finally {
  await browser.close()
}
