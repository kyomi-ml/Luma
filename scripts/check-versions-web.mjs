// Run against npm run build. All requests stay inside Playwright's local routes.
import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'

function bridge(mode) {
  // The fake host is the only output and media-control provider in this test.
  Object.defineProperty(navigator, 'mediaDevices', { value: new EventTarget() })
  Object.defineProperty(navigator, 'mediaSession', { value: undefined })
  const catalog = { id: '42', title: 'Catalog', artist: 'Synthetic', seconds: 33 }
  const restored = { ...catalog, title: 'Restored', audio: true }
  const local = { ...catalog, id: 'local-unit', file: 'unit', title: 'Local' }
  const row = mode === 'file' ? local : mode === 'catalog' ? { ...restored, changed: true } : catalog
  const state = (window.fixture = {
    volume: 0,
    queue: [row],
    lists: [{ id: 'list-1', title: 'Test playlist', kind: 'list', tracks: [catalog, restored] }],
    choices: ['catalog', 'quality'].includes(mode) ? { 42: 'catalog' } : {},
    position: 0,
    settings: {
      language: 'ru',
      sounds: false,
      updates: false,
      tray: false,
      autoplay: false,
      quality: 'best',
    },
  })
  window.streams = []
  window.lyricCalls = []
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen() {} },
    core: {
      async invoke(method, { name, args }) {
        switch (name) {
          case 'init':
            return location.origin + '/fixture.wav?file='
          case 'profileOpen':
            return { epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [] }
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite':
            Object.assign(state, structuredClone(args[0].value))
            return
          case 'chart':
            return []
          case 'versions':
            return { tracks: { 42: restored, 'local-unit': restored }, albums: {}, count: 1 }
          case 'cloud':
            return { connected: false, local: [], cached: [] }
          case 'device':
            return { id: 'test', name: 'Muted' }
          case 'lyrics':
            window.lyricCalls.push(args[1])
            return '[00:00.01]Fixture'
          case 'stream': {
            const [, original, quality] = args
            window.streams.push(args)
            if (original && ['lookup', 'broken'].includes(mode)) throw Error('Fixture unavailable')
            const missing = mode === 'broken' || (mode === 'fallback' && original)
            const preferred = mode === 'quality' && !original && quality === 'best'
            const tag = original && mode !== 'gone' ? 'Оригинал' : 'Catalog'
            return {
              url: location.origin + (missing || preferred ? '/missing.wav' : '/fixture.wav'),
              tag,
              preferred,
            }
          }
          default:
            return null
        }
      },
    },
  }
}

async function waitForPlaybackRecord(page, mode, errors) {
  // bounded() allows 15 s to open media. History is committed only after
  // playback starts or fails, and that write is independent of animation frames.
  try {
    await page.waitForFunction(() => window.fixture.counts && window.fixture.history?.length, undefined, {
      polling: 100,
      timeout: 20000,
    })
  } catch (error) {
    const progress = await page.evaluate(() => ({
      originals: window.streams.map((call) => call[1]),
      transport: document.querySelector('footer [data-transport]')?.dataset.transport,
      play: document.querySelector('footer .mainPlay')?.ariaLabel,
      counts: window.fixture.counts ?? null,
      historyRows: window.fixture.history?.length ?? 0,
    })).catch(() => null)
    throw new Error(`Missing playback record in ${mode}: ${JSON.stringify({ progress, errors })}`, { cause: error })
  }
}

const browser = await chromium.launch({
  ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
  headless: true,
  args: [
    '--mute-audio',
    '--disable-background-networking',
    '--disable-software-rasterizer',
    '--disable-features=HardwareMediaKeyHandling,GlobalMediaControls',
  ],
})
try {
  // Track the exact sequence of original flags sent to the service.
  for (const [mode, expected] of Object.entries({
    catalog: [false],
    file: [],
    original: [true],
    lookup: [true, false],
    fallback: [true, false],
    quality: [false, false],
    gone: [true],
    broken: [true, false],
  })) {
    const page = await browser.newPage({ viewport: { width: 1280, height: 830 }, serviceWorkers: 'block' })
    const errors = []
    page.on('pageerror', (e) => errors.push(e.message))
    page.setDefaultTimeout(12000)
    await page.route('**/*', serve)
    await page.route(origin + '/missing.wav', (route) => route.fulfill({ status: 404, body: '' }))
    await page.routeWebSocket('**/*', (socket) => socket.close())
    await page.addInitScript(bridge, mode)
    await page.goto(origin)
    const footer = page.locator('footer')
    if (expected[0]) {
      await footer.locator('.title').getByText('Restored').waitFor()
    }
    await footer.locator('.mainPlay').click()
    await waitForPlaybackRecord(page, mode, errors)
    const { streams, counts, history } = await page.evaluate(() => ({
      streams: window.streams,
      counts: window.fixture.counts,
      history: window.fixture.history,
    }))
    assert.deepEqual(
      streams.map((call) => call[1]),
      expected,
      mode,
    )
    if (mode === 'quality')
      assert.deepEqual(
        streams.map((call) => call[2]),
        ['best', 320],
      )
    assert.equal(history.length, 1, mode)
    assert.equal(history[0].failed, mode === 'broken', mode)
    assert.equal(counts.played, Number(mode !== 'broken'), mode)
    assert.equal(counts.failed, Number(mode === 'broken'), mode)
    assert.equal(counts.replaced, Number(mode === 'original'), mode)
    if (mode !== 'broken') {
      await footer.locator('.mainPlay[aria-label="Пауза"]').waitFor()
      if (mode !== 'file') {
        await footer.locator('[data-player-tool="lyrics"]').click()
        await page.waitForFunction(() => window.lyricCalls.length)
        assert.equal(await page.evaluate(() => window.lyricCalls.at(-1)), mode === 'original', mode)
      }
      if (['lookup', 'fallback', 'gone'].includes(mode)) {
        assert.equal(await footer.locator('.title').innerText(), 'Catalog')
        assert(!history[0].audio && !history[0].changed)
      }
    }
    if (mode === 'original') {
      await page.keyboard.press('Escape')
      await page.locator('aside').getByRole('button', { name: 'Test playlist' }).click()
      const choose = async (choice, title) => {
        await page.locator('.track[data-track="42"]').last().getByTitle('Ещё', { exact: true }).click()
        await page.getByRole('dialog').getByRole('button', { name: 'Версия трека', exact: true }).click()
        await page.getByRole('dialog').getByRole('button', { name: title, exact: true }).click()
        await page.waitForFunction((choice) => window.fixture.choices[42] === choice, choice)
        await footer.locator('.mainPlay[aria-label="Пауза"]').waitFor()
      }
      await choose('catalog', 'Яндекс Музыка')
      await footer.locator('.title').getByText('Catalog').waitFor()
      await choose('original', 'Восстановленная версия')
      await footer.locator('.title').getByText('Restored').waitFor()
      assert.deepEqual(await page.evaluate(() => window.streams.map((call) => call[1])), [true, false, true])
      console.log('PASS change version during playback using a restored playlist card')
    }
    assert.deepEqual(errors, [])
    console.log('PASS version selection', mode)
    await page.close()
  }
} finally {
  await browser.close()
}
