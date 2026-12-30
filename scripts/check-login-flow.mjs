import { waitForHost } from './host-test.mjs'
// Offline test of the release probe with the built UI. No executable or provider.
import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { account, flow, options } from './check-login-e2e.mjs'
import { checkProfileSwitch } from './profile-switch-fixture.mjs'
const { origin, serve } = await import(pathToFileURL(resolve('scripts/web-audio-fixture.mjs')))
assert.equal(options([], 'noctlume.exe').interactive, false)
assert.equal(options(['--exe', 'noctlume-3.0.0-Portable.exe', '--interactive']).interactive, true)
for (const args of [
  ['--interactive=false'],
  ['--exe', 'noctlume-Setup.exe'],
  ['--exe', 'noctlume.msi'],
  ['--unknown'],
]) {
  assert.throws(() => options(args, 'noctlume.exe'))
}

function fixture({ language, confirmed }) {
  let listener
  const identity = () => (localStorage.getItem('signedIn') ? { uid: '42', name: 'fixture-private' } : null)
  const emit = (event, data) => listener({ payload: { event, data } })
  window.__TAURI__ = {
    window: {
      getCurrentWindow: () => ({
        isFullscreen: async () => false,
        startDragging() {},
      }),
    },
    event: {
      listen(_, cb) {
        listener = cb
      },
    },
    core: {
      async invoke(method, { name }) {
        switch (name) {
          case 'init':
            return location.origin + '/'
          case 'profileOpen':
            return {
              account: identity(),
              online: !!identity(),
              epoch: 1,
              name: 'QA',
              unowned: [],
              groups: {},
              shared: [],
              people: [],
            }
          case 'storageRead':
            return { settings: { language, sounds: false, updates: false } }
          case 'versions':
            return { albums: {}, tracks: {}, count: 0 }
          case 'playlists':
            return { items: [] }
          case 'chart':
          case 'favorites':
            return []
          case 'device':
            return { id: '', name: 'QA' }
          case 'cloud':
            return { connected: false, cached: [], local: [] }
          case 'account':
            return identity()
          case 'login':
            localStorage.setItem('requested', 'yes')
            emit('code', { code: 'fixture-code', expires: 60 })
            if (confirmed)
              setTimeout(() => {
                localStorage.setItem('signedIn', 'yes')
                emit('account', identity())
              }, 1200)
            return
          case 'logout':
            localStorage.removeItem('signedIn')
            emit('account', null)
            return
          case 'stopLogin':
            localStorage.setItem('cancelled', 'yes')
            return
          case 'copyCode':
          case 'open':
            localStorage.setItem('unsafe', 'yes')
            throw Error('Forbidden')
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
  args: ['--mute-audio'],
})
try {
  const cached = await browser.newPage()
  await cached.evaluate(() => {
    window.music = { call: async () => ({ uid: '42', offline: true }) }
  })
  await assert.rejects(account(cached, true, 250), /Session status mismatch/)
  await assert.rejects(account(cached, false, 250), /Session status mismatch/)
  await assert.rejects(waitForHost(cached, async () => false, null, { timeout: 250 }), /Host state/)
  await waitForHost(cached, async (goal) => {
    window.count = (window.count ?? 0) + 1
    return window.count === goal
  }, 3)
  assert.equal(await cached.evaluate(() => window.count), 3)
  await cached.close()
  console.log('PASS cached offline identity counts as neither verified online nor signed out')
  for (const language of ['ru', 'en'])
    for (const interactive of [false, true]) {
      const context = await browser.newContext({
        viewport: { width: 1330, height: 875 },
        serviceWorkers: 'block',
      })
      await context.route('**/*', serve)
      await context.routeWebSocket('**/*', (socket) => socket.close())
      await context.addInitScript(fixture, {
        language,
        confirmed: interactive,
      })
      const messages = []
      let errors = 0
      let runs = 0
      await flow(
        async (test, signedIn) => {
          runs++
          const p = await context.newPage()
          p.on('pageerror', () => errors++)
          p.setDefaultTimeout(7500)
          await p.goto(origin)
          await p.locator('main').waitFor()
          await test(p)
          assert.equal(await p.evaluate(() => !!localStorage.signedIn), signedIn)
          assert.equal(await p.evaluate(() => !!localStorage.unsafe), false)
          assert.equal(await p.evaluate(() => !!localStorage.cancelled), !interactive)
          assert.equal(await p.evaluate(() => !!localStorage.requested), true)
          await p.close()
        },
        interactive,
        (message) => messages.push(message),
        6500,
      )
      assert.equal(errors, 0)
      assert.equal(runs, interactive ? 3 : 1)
      assert.doesNotMatch(messages.join('\n'), /fixture|42/)
      console.log(
        'PASS offline fixture',
        language,
        interactive ? 'approval, restart, sign-out, restart' : 'prompt, cancel',
      )
      await context.close()
    }
  await checkProfileSwitch(browser, origin, serve)
} finally {
  await browser.close()
}
