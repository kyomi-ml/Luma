// Windows WebView2. TEST_EXE must name the packaged player. Never use an existing profile.
import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { mkdirSync, statSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { launch, waitForHost } from './host-test.mjs'
import { silentWave } from './fixture.mjs'
import { sleeves } from './preview/art.mjs'
import manifest from '../package.json' with { type: 'json' }

const exe = process.env.TEST_EXE
assert(exe && /\.exe$/i.test(exe) && statSync(exe).isFile(), 'Set TEST_EXE to the packaged player')
assert(!/-(Setup|Uninstall)\.exe$/i.test(exe), 'Use the player, not an installer')
const profile = 'vinyl-' + randomUUID()
const output = join('.cache', 'vinyl-native', profile)
const root = resolve('.cache/v05/qa-' + profile, 'nosociety-music/profile/v5')
mkdirSync(root, { recursive: true })
mkdirSync(output, { recursive: true })
console.log('Screenshots', output)

const audio = 'audio' + randomUUID().replaceAll('-', '')
const arts = Array.from({ length: 4 }, () => 'art' + randomUUID().replaceAll('-', ''))
const paths = { [audio]: join(root, 'vinyl.wav') }
for (const key of arts) paths[key] = join(root, key + '.png')
const seconds = 192
writeFileSync(paths[audio], silentWave(seconds))
writeFileSync(join(root, 'files.json'), JSON.stringify(paths))
const track = {
  id: 'local-' + audio,
  file: audio,
  seconds,
  title: 'Свет в окне',
  artist: 'Лунный архив',
  album: 'Ночной экспресс',
  cover: 'nm://app/files/' + arts[0],
}
const state = {
  settings: {
    language: 'ru',
    sounds: false,
    autoplay: false,
    updates: false,
    originals: false,
    tray: false,
    motion: true,
    artMotion: true,
    resume: true,
    privateMode: true,
    keysOn: false,
    discord: false,
    localContinuation: 'stop',
    searchSource: 'На устройстве',
  },
  volume: 0,
  queue: [track],
  files: [track],
  position: 0,
  likes: [track],
  homeLayout: { start: 'home' },
  resume: { id: track.id, time: 72 },
  lists: ['За полночь', 'Музыка для чтения', 'По дороге домой'].map((title, i) => ({
    id: 'night-' + i,
    title,
    kind: 'list',
    cover: 'nm://app/files/' + arts[i + 1],
    tracks: [track],
  })),
}

// Keep the real file service, profile store, audio transport, window commands and events.
// Only the guest's first boot precedes this guard. No external artwork or chart in the screenshots.
function isolateCatalog() {
  let bridge
  window.vinylCommands = []
  Object.defineProperty(window, 'music', {
    get: () => bridge,
    set(api) {
      bridge = {
        ...api,
        async call(op, ...args) {
          if (op === 'chart') return []
          if (op === 'presence' || op === 'refresh') return
          if (op === 'stream') throw Error('A local WAV was expected')
          if (op === 'window' && /fullscreen/i.test(args[0])) window.vinylCommands.push(args[0])
          return api.call(op, ...args)
        },
      }
    },
  })
}

await launch(
  async (page, ctx) => {
    const version = await page.evaluate(() => window.__TAURI__.app.getVersion())
    assert.equal(version, manifest.version, 'Build the current player first')
    const call = (...args) => page.evaluate((args) => window.music.call(...args), args)
    const info = await call('profileInfo')
    assert(!info.online && info.people.length === 1 && info.owner === 1, 'Expected a new local guest')
    assert.deepEqual(info.unowned.slice().sort(), Object.keys(paths).sort(), 'Unexpected QA file bindings')
    assert.equal((await call('storageRead')).files?.length || 0, 0, 'Expected an empty profile')
    await page.route(/^https?:\/\/(?!tauri\.localhost\b|ipc\.localhost\b|127\.0\.0\.1\b|localhost\b)/i, (r) =>
      r.abort(),
    )
    await page.routeWebSocket('**/*', (socket) => socket.close())
    await page.addInitScript(isolateCatalog)
    const images = await page.evaluateHandle(sleeves)
    try {
      const data = await images.evaluate((xs) => [xs[0], xs[5], xs[2], xs[9]])
      data.forEach((url, i) => writeFileSync(paths[arts[i]], Buffer.from(url.split(',')[1], 'base64')))
    } finally {
      await images.dispose()
    }
    await call('chooseLocal', 'Слушатель')
    await page.reload()
    await page.locator('.profile strong').filter({ hasText: 'Слушатель' }).waitFor()
    await call('importSelected', { groups: [], files: true })
    await call('storageWrite', state)
    await page.reload()
    await page.locator('footer .title').filter({ hasText: track.title }).waitFor()
    const profileInfo = await call('profileInfo')
    assert(!profileInfo.online && profileInfo.name === 'Слушатель' && !profileInfo.unowned.length)
    assert.equal((await call('storageRead')).volume, 0)
    const room = page.locator('.room')
    const picture = room.getByRole('button', { name: 'Обложка на этикетке', exact: true })
    const fullscreen = page.getByRole('button', { name: 'Во весь экран', exact: true })
    async function shot(name) {
      const text = await page.locator('body').innerText()
      assert(!/[a-z]:[\\/]|https?:\/\/|@/i.test(text), 'Unexpected private data in preview')
      assert(text.includes(track.title) && text.includes(track.artist) && text.includes('Слушатель'))
      assert.equal(await page.locator('dialog[open],.toast').count(), 0, 'Unexpected overlay')
      await page.screenshot({ path: join(output, name + '.png') })
    }
    const cdp = await ctx.newCDPSession(page)
    try {
      // Match the existing documentation viewport only for the two windowed captures.
      await cdp.send('Emulation.setDeviceMetricsOverride', {
        width: 1330,
        height: 875,
        deviceScaleFactor: 1,
        mobile: false,
      })
      await page.locator('footer .mainPlay').click()
      await page.locator('footer .mainPlay[aria-label="Пауза"]').waitFor()
      await page.locator('footer .title').click()
      await room.getByRole('radio', { name: 'Винил', exact: true }).click()
      await room.getByRole('radio', { name: 'Серебро', exact: true }).click()
      await room.locator('.discPlatter[data-finish=silver]').waitFor()
      await page.waitForFunction(() => document.querySelector('.discLabel img')?.naturalWidth > 0)
      await page.locator('.waveSeek input').fill('72')
      await page.waitForFunction(() => document.querySelector('.waveSeek input').valueAsNumber > 70)
      await page.mouse.move(350, 170)
      await page.waitForTimeout(1700)
      await shot('vinyl-art')
      await picture.click()
      // Capture the stamped label upright using the actual reduced motion preference.
      await page.emulateMedia({ reducedMotion: 'reduce' })
      await room.locator('.vinylStamp').waitFor()
      assert.equal(await picture.getAttribute('aria-pressed'), 'false')
      await page.mouse.move(350, 170)
      await page.waitForTimeout(800)
      await shot('vinyl')
      await page.emulateMedia({ reducedMotion: 'no-preference' })
    } finally {
      await cdp.send('Emulation.clearDeviceMetricsOverride')
      await cdp.detach()
    }

    await fullscreen.click()
    await page.locator('.windowBtns .expand[aria-pressed=true]').waitFor()
    await waitForHost(page, () => window.__TAURI__.window.getCurrentWindow().isFullscreen())
    await page.waitForTimeout(3100)
    for (const selector of ['.libraryTabs', '.roomBar', '.vinylOptions', 'footer .mainPlay']) {
      const control = page.locator(selector)
      assert(await control.isVisible(), selector)
      assert.equal(await control.evaluate((el) => getComputedStyle(el).opacity), '1', selector)
    }
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await shot('vinyl-idle')
    await page.keyboard.press('Escape')
    await room.waitFor({ state: 'detached' })
    await waitForHost(page, async () => !(await window.__TAURI__.window.getCurrentWindow().isFullscreen()))
    await page.waitForTimeout(1050)
    assert.deepEqual(await page.evaluate(() => window.vinylCommands), ['toggleFullscreen', 'exitFullscreen'])
    await page.locator('footer .mainPlay[aria-label="Пауза"]').click()
    const saved = await call('storageRead')
    assert.equal(saved.settings.stage, 'Винил')
    assert.equal(saved.settings.vinylFinish, 'silver')
    assert.equal(saved.settings.vinylArtwork, false)
    assert.equal(saved.volume, 0)
    console.log(
      'PASS',
      version,
      'WebView2, synthetic local WAV, silver finish, label, persistent controls, fullscreen, Esc, saved settings',
    )
  },
  { profile, exe, packaged: true },
)
