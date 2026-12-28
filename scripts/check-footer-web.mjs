// Run after npm run build. A local fixture supplies the host and a silent WAV.
import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'

function installBridge() {
  const mode = location.search.slice(1)
  // Keep hot-plug events and media actions isolated from the host machine.
  Object.defineProperty(navigator, 'mediaDevices', { value: new EventTarget() })
  Object.defineProperty(navigator, 'mediaSession', { value: undefined })
  window.fixtureOutput = 'test'
  const state = {
    volume: mode === 'muted' ? 0 : 0.7,
    beforeMute: 0.7,
    queue:
      mode === 'empty'
        ? []
        : ['21', '22'].map((id) => ({
            id,
            title: 'Fixture ' + id,
            artist: 'Synthetic artist',
            seconds: 33,
          })),
    position: 0,
    settings: {
      language: mode === 'en' ? 'en' : 'ru',
      sounds: false,
      updates: false,
      originals: false,
      tray: false,
      autoplay: false,
      lastSoundOutput: 'test',
    },
  }
  window.commands = []
  if (mode === 'intro') {
    Object.defineProperty(window, 'speechSynthesis', {
      value: {
        speaking: true,
        cancel() {
          this.speaking = false
          window.commands.push('skip')
        },
      },
    })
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
            Object.assign(state, args[0].value)
            return
          case 'chart':
            return []
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'cloud':
            return { connected: false, local: [], cached: [] }
          case 'device':
            if (!window.fixtureOutput) throw Error('Fixture output unavailable')
            return { id: window.fixtureOutput, name: 'Muted' }
          case 'lyrics':
            return ''
          case 'stream':
            return { url: location.origin + '/fixture.wav', tag: 'Wave' }
          case 'window':
            window.commands.push(args[0])
            return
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
  args: [
    '--mute-audio',
    '--disable-background-networking',
    '--disable-features=HardwareMediaKeyHandling,GlobalMediaControls',
  ],
})
try {
  const page = await browser.newPage({ viewport: { width: 870, height: 640 }, serviceWorkers: 'block' })
  page.setDefaultTimeout(7500)
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.addInitScript(installBridge)
  const tools = page.locator('footer .tools')
  const more = tools.locator('[aria-haspopup="menu"]')
  const menu = tools.getByRole('menu')
  const action = (name) => tools.locator('[data-player-tool="' + name + '"]')
  const button = (name) => tools.getByRole('button', { name, exact: true })
  const volume = tools.getByRole('slider', { name: 'Громкость', exact: true })
  const compactLabels = ['Ещё', 'Очередь', 'Звук']
  const compactTools = compactLabels.reduce(
    (row, name) => row.filter({ has: page.getByRole('button', { name, exact: true }) }),
    page.locator('footer .tools.compactTools'),
  )
  const focus = (selector) => page.waitForFunction((s) => document.activeElement.matches(s), selector)
  const key = (name) => page.keyboard.press(name)
  const width = (width) => page.setViewportSize({ width, height: 640 })
  const closed = async () => {
    await menu.waitFor({ state: 'detached' })
    assert.equal(await more.getAttribute('aria-expanded'), 'false')
  }
  const start = async (mode) => {
    await page.goto(origin + '/?' + mode)
    await page.locator('.homeView').waitFor()
    await more.waitFor()
  }
  await start('ru')
  const progress = page.locator('footer .progress')
  assert.equal(await progress.getByRole('button').count(), 0)
  assert.equal(await progress.locator('small').count(), 2)
  assert.equal(await progress.getByRole('slider').count(), 1)
  for (const w of [870, 980, 1050]) {
    await width(w)
    // On a cold Windows runner, layout and accessibility can settle on
    // different frames. Wait once for all named controls in the same row.
    try {
      await compactTools.waitFor({ timeout: 15000 })
    } catch (error) {
      const observed = await tools.getByRole('button').evaluateAll((nodes) => nodes.map((n) => n.ariaLabel))
      throw new Error(`Compact footer at ${w}px: ${JSON.stringify({ observed, errors })}`, { cause: error })
    }
    await more.waitFor()
    for (const name of compactLabels) assert.ok(await button(name).isVisible(), name + ' visible at ' + w)
    assert.ok(await button('Звук').isEnabled(), 'Mute enabled at ' + w)
    assert.ok(await volume.isVisible(), 'Volume visible at ' + w)
    assert.equal(await page.locator('footer .controls button:visible').count(), 5)
    assert.equal(await tools.getByRole('button').count(), 3)
    assert.ok(
      await tools.evaluate((el) => {
        const area = el.getBoundingClientRect()
        const rects = [...el.querySelectorAll('button,input')].map((x) => x.getBoundingClientRect())
        return rects.every(
          (r, i) =>
            r.width >= 32 &&
            r.left >= area.left &&
            r.right <= area.right &&
            (!i || r.left >= rects[i - 1].right),
        )
      }),
      'No overlapping or clipped controls at ' + w,
    )
  }
  await width(870)
  await button('Очередь').click()
  await page.locator('[data-panel="queue"]').waitFor()
  await more.click()
  assert.deepEqual(await menu.getByRole('menuitem').allTextContents(), [
    'Текст песни',
    'О треке',
    'Таймер сна',
    'Эквалайзер',
  ])
  await focus('[data-player-tool="lyrics"]')
  await key('ArrowUp')
  await focus('[data-player-tool="eq"]')
  await key('ArrowDown')
  await focus('[data-player-tool="lyrics"]')
  await key('Escape')
  await closed()
  await focus('[aria-haspopup="menu"]')
  assert.ok(await page.locator('[data-panel="queue"]').isVisible())
  assert.deepEqual(await page.evaluate(() => window.commands), [])
  await key('ArrowUp')
  await focus('[data-player-tool="eq"]')
  await key('Home')
  await key('ArrowDown')
  await focus('[data-player-tool="info"]')
  await action('info').click()
  await page.locator('[data-panel="info"]').waitFor()
  await closed()
  await more.click()
  assert.equal(await action('info').getAttribute('aria-current'), 'true')
  await action('lyrics').click()
  await page.locator('[data-panel="lyrics"]').waitFor()
  await more.click()
  await key('End')
  await key('ArrowUp')
  await focus('[data-player-tool="sleep"]')
  await key('Enter')
  await page.locator('dialog[open]').waitFor()
  await key('Escape')
  await page.locator('dialog[open]').waitFor({ state: 'detached' })
  await more.click()
  await action('sleep').click()
  await page.locator('dialog[open] .menu button').first().click()
  await more.click()
  assert.equal(await action('sleep').getAttribute('aria-current'), 'true')
  await key('Tab')
  await focus('footer .tools button[aria-label="Очередь"]')
  await closed()
  await more.click()
  await key('Shift+Tab')
  assert.equal(await progress.getByRole('slider').isEnabled(), false)
  await focus('footer .controls button[aria-label="Повтор"]')
  await closed()
  await more.click()
  await key('Control+k')
  await focus('input')
  await closed()
  await volume.press('ArrowLeft')
  assert.equal(await volume.inputValue(), '0.69')
  await more.click()
  await button('Звук').click()
  await closed()
  assert.equal(await volume.inputValue(), '0')
  await button('Звук').click()
  assert.equal(await volume.inputValue(), '0.69')
  await page.locator('footer .mainPlay').click()
  await page.locator('footer .progress input:enabled').waitFor()
  await more.click()
  await key('Shift+Tab')
  await focus('footer .progress input')
  await closed()
  await page.locator('footer .sourceInfo').click()
  await page.locator('dialog[open]').waitFor()
  await key('Escape')
  await page.locator('dialog[open]').waitFor({ state: 'detached' })
  await more.click()
  await key('Control+ArrowRight')
  await page.locator('.currentTrack .title').getByText('Fixture 22').waitFor()
  await key('Escape')
  await page.locator('footer').getByRole('button', { name: 'Открыть трек', exact: true }).click()
  await page.locator('.roomBar').waitFor()
  assert.ok(await more.isVisible())
  await page.getByRole('button', { name: 'Вернуться к списку', exact: true }).click()
  await page.locator('.room').waitFor({ state: 'detached' })
  await more.click()
  await key('End')
  await width(1051)
  // The focused menu item and its replacement button both have data-player-tool="eq".
  // Wait for the matchMedia change to swap the controls before checking focus.
  await more.waitFor({ state: 'detached' })
  await focus('[data-player-tool="eq"]')
  for (const w of [1051, 1366]) {
    await width(w)
    assert.equal(await more.count(), 0)
    assert.deepEqual(await tools.getByRole('button').evaluateAll((buttons) => buttons.map((b) => b.title)), [
      'Текст песни',
      'О треке',
      'Таймер сна',
      'Очередь',
      'Эквалайзер',
      'Звук',
    ])
  }
  await width(870)
  await focus('[aria-haspopup="menu"]')
  await key('Enter')
  await action('eq').click()
  await page.locator('.prefsNav').waitFor()
  console.log(
    'PASS footer at 870/980/1050/1051/1366, queue, info, lyrics, sleep, volume, source, track page, EQ and keyboard',
  )

  // An unavailable output must pause playback without hiding mute. A new
  // device must keep the mute until the user explicitly restores the level.
  await start('muted')
  const mute = button('Звук')
  const play = page.locator('footer .mainPlay')
  const changeOutput = async (id, status) => {
    await page.evaluate((id) => {
      window.fixtureOutput = id
      navigator.mediaDevices.dispatchEvent(new Event('devicechange'))
    }, id)
    await page.locator('footer [data-transport="' + status + '"]').waitFor()
    assert.equal(await play.getAttribute('aria-label'), 'Играть')
    assert.equal(await volume.inputValue(), '0')
    assert.ok(await mute.isVisible())
    assert.ok(await mute.isEnabled())
  }
  await mute.waitFor()
  assert.equal(await volume.inputValue(), '0')
  await play.click()
  await page.locator('footer .sourceInfo').waitFor()
  await changeOutput('', 'blocked')
  await mute.click()
  assert.equal(await volume.inputValue(), '0.25')
  await mute.click()
  await changeOutput('replacement', 'device')
  await page.locator('footer [data-transport="device"] button').click()
  await page.locator('footer .sourceInfo').waitFor()
  assert.equal(await volume.inputValue(), '0')
  await mute.click()
  assert.equal(await volume.inputValue(), '0.25')
  console.log('PASS muted startup, output loss, replacement, manual resume and safe unmute')

  await page.emulateMedia({ reducedMotion: 'reduce' })
  await start('en')
  await button('More').click()
  assert.deepEqual(await menu.getByRole('menuitem').allTextContents(), [
    'Lyrics',
    'About this track',
    'Sleep timer',
    'Equalizer',
  ])
  assert.equal(await action('eq').evaluate((b) => getComputedStyle(b).transitionDuration), '0s')
  await width(740)
  await tools.waitFor({ state: 'hidden' })
  // Let the browser dispatch blur from the newly hidden, focused item
  // before making the tools visible again on a busy machine.
  await menu.waitFor({ state: 'detached' })
  assert.equal(await page.locator('footer .controls button:visible').count(), 2)
  await page.locator('footer [data-next-track]').waitFor()
  await width(870)
  await more.waitFor()
  await closed()
  await start('empty')
  await more.click()
  assert.ok(await action('lyrics').isDisabled())
  assert.ok(await action('info').isDisabled())
  await focus('[data-player-tool="sleep"]')
  await key('ArrowUp')
  await focus('[data-player-tool="eq"]')
  await start('intro')
  await more.click()
  // Active system speech must never inject a skip button or be cancelled by the player.
  assert.equal(await action('skip').count(), 0)
  assert.deepEqual(await page.evaluate(() => window.commands), [])
  assert.deepEqual(errors, [])
  console.log('PASS English, reduced motion, touch controls, empty queue, system speech isolation, no page errors')
} finally {
  await browser.close()
}
