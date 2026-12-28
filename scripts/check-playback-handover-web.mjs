// A delayed second stream keeps the outgoing media element playing after
// selection has changed. Only the local, silent fixture reaches the browser.
import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'
import { armDegrees } from '../src/turntable.mjs'
import { listenReport } from '../src/manualListens.mjs'

function bridge() {
  const state = {
    volume: 0,
    position: 0,
    queue: [33, 28, 33].map((seconds, i) => ({
      id: String(i + 1),
      title: 'Track ' + (i + 1),
      artist: 'Fixture',
      seconds,
    })),
    files: [],
    settings: {
      sounds: false,
      updates: false,
      autoplay: false,
      privateMode: location.search === '?private',
      solid: true,
      eco: true,
      fade: 8,
      adaptiveTransition: false,
      gapless: false,
      stage: 'Текст',
    },
  }
  window.fixture = state
  const delayedLength = location.search === '?length'
  if (delayedLength) state.queue[1].seconds = 0
  const play = HTMLMediaElement.prototype.play
  HTMLMediaElement.prototype.play = function () {
    if (delayedLength && this.src.endsWith('?2')) {
      window.outgoing = window.audio
      Object.defineProperty(this, 'duration', { configurable: true, value: NaN })
    }
    window.audio = this
    return play.call(this)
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
            return { epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [] }
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite':
            Object.assign(state, structuredClone(args[0].value))
            return
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'chart':
            return []
          case 'device':
            return { id: '', name: 'Test' }
          case 'caption':
            window.shownCaption = args[0]
            return
          case 'lyrics':
            return [
              '[00:00.00]Intro ' + args[0],
              '[00:..]Bad fraction',
              '[00:1.2.3]Bad dots',
              '[00:60]Out of range',
              '[' + '9'.repeat(320) + ':00]Overflow',
              '[00:10.125]Middle',
              '[00:22]Final',
            ].join('\n')
          case 'stream': {
            if (args[0] === '2') {
              const outgoing = window.audio
              window.ticks = 0
              const tick = () => window.ticks++
              outgoing.addEventListener('timeupdate', tick)
              await new Promise((resolve) => {
                window.release = resolve
              })
              outgoing.removeEventListener('timeupdate', tick)
            }
            return { url: location.origin + '/fixture.wav?' + args[0], tag: 'Wave' }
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
  const page = await browser.newPage({ viewport: { width: 1060, height: 740 }, serviceWorkers: 'block' })
  page.setDefaultTimeout(7500)
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.addInitScript(bridge)
  const seek = page.locator('footer .waveSeek input')
  const play = page.locator('footer .mainPlay')
  const sheet = page.locator('.room .lyrics')
  const middle = sheet.getByRole('button', { name: 'Middle', exact: true })
  async function transition(query = '') {
    await page.goto(origin + '/' + query)
    await play.click()
    await page.waitForFunction(() => window.audio?.currentTime > 0.1)
    await page.locator('footer .title').click()
    await sheet.getByText('Intro 1').waitFor()
    await seek.fill('26')
    await sheet.getByText('Intro 2').waitFor()
    await page.waitForFunction(() => window.ticks >= 2)
  }
  await transition()
  assert(await seek.isDisabled())
  assert(await page.evaluate(() => !window.audio.paused && window.audio.currentTime >= 26))
  await page.evaluate(() => window.audio.dispatchEvent(new Event('durationchange')))
  await page.evaluate(
    () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
  )
  const pending = await page.evaluate(() => {
    const wave = document.querySelector('.waveSeek')
    const input = wave.querySelector('input')
    return {
      elapsed: input.valueAsNumber,
      duration: Number(input.max),
      progress: parseFloat(wave.style.getPropertyValue('--position')),
      lyric: document.querySelector('.room .lyrics .current')?.textContent,
    }
  })
  assert.deepEqual(pending, { elapsed: 0, duration: 28, progress: 0, lyric: 'Intro 2' })
  await middle.click()
  assert(await page.evaluate(() => window.audio.currentTime >= 26), 'Seek changed the outgoing slot')
  await page.evaluate(() => window.release())
  await page.waitForFunction(
    () => !document.querySelector('.waveSeek input').disabled && window.audio.src.endsWith('?2'),
  )
  await page.waitForFunction(() => window.audio.currentTime > 0.2)
  assert(Number(await seek.inputValue()) < 4)
  assert.equal(await seek.getAttribute('max'), '33')
  console.log('PASS delayed crossfade, outgoing ticks and metadata, initial position and lyrics')

  await play.click()
  await page.waitForFunction(() => window.audio.paused)
  assert.deepEqual(await sheet.locator('button').allTextContents(), ['Intro 2', 'Middle', 'Final'])
  assert.deepEqual(await sheet.locator('p').allTextContents(), [
    '[00:..]Bad fraction',
    '[00:1.2.3]Bad dots',
    '[00:60]Out of range',
    '[' + '9'.repeat(320) + ':00]Overflow',
  ])
  await middle.press('Enter')
  await page.waitForFunction(() => Math.abs(window.audio.currentTime - 10.125) < 0.001)
  // Exercise the transport guard independently of the parser.
  await middle.evaluate((button) => {
    const time = button.dataset.time
    button.dataset.time = 'NaN'
    button.click()
    button.dataset.time = time
  })
  assert(await page.evaluate(() => Math.abs(window.audio.currentTime - 10.125) < 0.001))
  await page.locator('footer [data-player-tool=lyrics]').click()
  await page.locator('.inspectorScroll').getByRole('button', { name: 'Текст поверх окон' }).click()
  await page.waitForFunction(() => window.shownCaption === 'Middle')
  assert.deepEqual(errors, [])
  console.log('PASS invalid LRC stays readable, fractional keyboard seek and non-finite seek rejection')

  await transition('?length')
  await page.evaluate(() => window.release())
  await page.waitForFunction(() => window.fixture.journal?.length === 2)
  await page.evaluate(() => {
    Object.defineProperty(window.outgoing, 'duration', { configurable: true, value: 182 })
    window.outgoing.dispatchEvent(new Event('durationchange'))
  })
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))))
  assert.deepEqual(await page.evaluate(() => window.fixture.journal.map(row => row.seconds)), [0, 33])
  await page.evaluate(() => {
    delete window.audio.duration
    window.audio.dispatchEvent(new Event('durationchange'))
  })
  await page.waitForFunction(() => window.fixture.journal[0].seconds === 33)
  const journal = await page.evaluate(() => window.fixture.journal)
  const events = journal.map(row => ({ id: row.eventId, at: row.at, ms: 17000 }))
  const report = listenReport('listenbrainz', journal, { events }, { from: 0, to: journal[0].at + 1 })
  assert.deepEqual(report.items.map(row => [row.title, row.duration]), [['Track 1', 33000], ['Track 2', 33000]])
  console.log('PASS late media duration only updates its own journal event and exported listen')

  await transition('?private')
  await page.getByRole('radio', { name: 'Винил', exact: true }).click()
  const arm = page.locator('.deckArm')
  const angle = await arm.evaluate((el) => parseFloat(el.style.transform.slice(7)))
  assert(Math.abs(angle - armDegrees(0, 28)) < 0.01)
  await page.getByRole('radio', { name: 'Текст', exact: true }).click()
  await page.locator('footer [data-next-track]').click()
  await sheet.getByText('Intro 3').waitFor()
  await page.waitForFunction(() => window.audio.src.endsWith('?3') && !window.audio.paused)
  await page.evaluate(() => window.release())
  await page.waitForFunction(() => window.audio.currentTime > 0.4)
  assert(await page.evaluate(() => window.audio.src.endsWith('?3')))
  assert.deepEqual(errors, [])
  console.log('PASS manual skip supersedes the pending automatic transition')

  const repeat = page.locator('footer').getByRole('button', { name: 'Повтор', exact: true })
  await repeat.click()
  await repeat.click()
  await page.evaluate(() => {
    window.beforeRepeat = window.audio
  })
  await seek.fill('32.5')
  await page.waitForFunction(() => window.audio !== window.beforeRepeat && !window.audio.paused)
  assert(await page.evaluate(() => window.audio.src.endsWith('?3') && window.audio.currentTime < 3))
  await sheet.locator('.current', { hasText: 'Intro 3' }).waitFor()
  // The local lyrics remain readable in private mode, but the floating
  // caption must not reveal the song to another application.
  await page.locator('footer [data-player-tool=lyrics]').click()
  await page.locator('.inspectorScroll').getByRole('button', { name: 'Текст поверх окон' }).click()
  await page.waitForFunction(() => window.shownCaption !== undefined)
  assert.equal(await page.evaluate(() => window.shownCaption), 'noctlume')
  assert.deepEqual(errors, [])
  console.log('PASS repeat restarts the same recording and its lyrics, private floating caption stays hidden')
} finally {
  await browser.close()
}
