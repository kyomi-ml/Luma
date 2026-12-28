import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'
import { soundCloudLink } from '../src/soundcloud.mjs'

const track = 'https://soundcloud.com/test-account/test-recording'
const list = 'https://soundcloud.com/test-account/sets/test-list'
function bridge() {
  if (window !== window.top) return
  const files = [{ id: 'local-1', file: 'key-1', title: 'Synthetic silence', artist: 'Test', seconds: 33 }]
  const state = (window.fixture = {
    settings: {
      language: location.search.slice(1),
      sounds: false,
      updates: false,
      autoplay: false,
      originals: false,
      searchSource: 'На устройстве',
    },
    files,
    queue: files,
    position: 0,
    homeLayout: { start: 'home' },
    volume: 0,
  })
  window.calls = []
  window.widgetEvents = []
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: {
      listen(name, receive) {
        if (name === 'music') window.signalHost = (event, data) => receive({ payload: { event, data } })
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
            Object.assign(state, structuredClone(args[0].value))
            return
          case 'versions':
            return { albums: {}, tracks: {}, count: 0 }
          case 'chart':
            return []
          case 'device':
            return { id: '', name: 'Test' }
          case 'fileUrl':
            return location.origin + '/fixture.wav'
          case 'cloud':
            return { connected: false, cached: [], local: [] }
          case 'search':
          case 'searchLocal':
          case 'open':
          case 'soundcloudCancel':
          case 'soundcloud':
            window.calls.push([name, ...args])
            if (name !== 'soundcloud') return null
            if (window.waiting)
              await new Promise((resolve) => {
                window.done = resolve
              })
            if (window.failOnce) {
              window.failOnce = false
              return { error: 'unavailable' }
            }
            window.widgetTicket = args[1]
            return {
              url: args[0],
              id: '123',
              kind: args[0].includes('/sets/')
                ? 'playlists'
                : new URL(args[0]).pathname.split('/').length === 2
                  ? 'users'
                  : 'tracks',
            }
          case 'soundcloudStatus':
            window.widgetEvents.push([name, ...args])
            if (window.holdStatus) {
              window.holdStatus = false
              return new Promise((resolve) => { window.releaseStatus = resolve })
            }
            if (window.expiredTicket === args[0]) return false
            return { available: true, assisted: false }
          case 'soundcloudCheck':
            window.widgetEvents.push([name, ...args])
            if (window.holdCheck) {
              window.holdCheck = false
              await new Promise((resolve) => { window.releaseCheck = resolve })
            }
            return {
              metadata: 'direct', assets: 'direct', player: args[0] ? 'backup' : 'direct',
              api: 'direct', available: true,
            }
          case 'soundcloudClose':
          case 'soundcloudCancelCheck':
            window.widgetEvents.push([name, ...args])
            return true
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
  args: ['--mute-audio', '--disable-background-networking'],
})
try {
  for (const [locale, width, height] of [
    ['ru', 1330, 875],
    ['en', 870, 600],
  ]) {
    const page = await browser.newPage({ viewport: { width, height }, serviceWorkers: 'block' })
    page.setDefaultTimeout(7500)
    const errors = [],
      frames = []
    page.on('pageerror', (err) => errors.push(err.message))
    await page.routeWebSocket('**/*', (ws) => ws.close())
    await page.route('**/*', async (route) => {
      const url = new URL(route.request().url())
      if (url.origin !== 'https://w.soundcloud.com') return serve(route)
      frames.push({ url: url.href, referer: route.request().headers().referer })
      return route.fulfill({
        contentType: 'text/html',
        body: '<!DOCTYPE html><button>Widget fixture</button>',
      })
    })
    await page.addInitScript(bridge)
    await page.goto(origin + '/?' + locale)
    const search = page.locator('.bar .search input')
    const panel = page.locator('.scPanel')
    const input = panel.locator('.scField input')
    const submit = panel.locator('button[type=submit]')
    const frame = panel.locator('iframe')
    const calls = () => page.evaluate(() => window.calls)
    const enter = async (field, text) => {
      await field.fill(text)
      await field.press('Enter')
    }
    await page.locator('.shell').waitFor()
    await enter(search, track + '?secret_token=removed')
    await panel.getByRole('alert').waitFor()
    assert.equal(await input.inputValue(), '')
    assert.deepEqual(await calls(), [])
    for (const text of [
      track + '/s-private',
      'https://example.invalid/a/b',
      'file:///c:/users/test',
      'https://soundcloud.com.example.net/a/b',
    ]) {
      await enter(input, text)
      await panel.getByRole('alert').waitFor()
      assert.deepEqual(await calls(), [])
    }
    await enter(input, 'Artist & Artist')
    assert.deepEqual(await calls(), [['open', 'soundcloudSearch', 'Artist & Artist']])
    await enter(search, track + '?si=discard#t=0:08')
    await page.waitForFunction((url) => document.querySelector('.scField input')?.value === url, track)
    assert.equal(frames.length, 0)
    assert.equal(await page.evaluate(() => JSON.stringify(window.fixture).includes('soundcloud.com')), false)
    await panel.locator('.scNetwork summary').click()
    await panel.locator('.scTest button').click()
    await panel.locator('.scTest [role=status]').waitFor()
    await panel.locator('.scNetwork input[type=checkbox]').last().check()
    await page.locator('.mainPlay').click()
    await page.waitForFunction(() => Number(document.querySelector('.progress input')?.max) > 0)
    await page.evaluate(() => {
      window.failOnce = true
    })
    await submit.click()
    await panel.getByRole('alert').waitFor()
    assert.equal(await frame.count(), 0)
    await submit.click()
    await frame.waitFor()
    await page.frameLocator('.scFrame').getByRole('button', { name: 'Widget fixture' }).waitFor()
    assert.equal(frames.length, 1)
    assert.equal(frames[0].referer, undefined)
    assert.equal(new URL(frames[0].url).searchParams.get('auto_play'), 'false')
    assert.equal(new URL(frames[0].url).searchParams.get('show_comments'), 'true')
    assert(!frames[0].url.includes('discard'))
    assert.equal(await frame.getAttribute('sandbox'), 'allow-scripts allow-same-origin')
    assert(await panel.evaluate((el) => el.scrollWidth <= el.clientWidth + 1))
    assert.equal((await calls()).filter((c) => c[0] === 'soundcloud').length, 2)
    await page.locator('.mainPlay').click()
    await frame.waitFor({ state: 'detached' })
    await enter(input, list)
    await frame.waitFor()
    assert.equal(await frame.getAttribute('height'), '370')
    await page.frameLocator('.scFrame').getByRole('button', { name: 'Widget fixture' }).waitFor()
    // Let the host session expire while the WebView is suspended. The user
    // must keep the original link and explicitly choose to open it again.
    const lost = await page.evaluate(() => {
      window.signalHost('window-suspended', true)
      window.expiredTicket = window.widgetTicket
      window.signalHost('window-suspended', false)
      return window.widgetTicket
    })
    await frame.waitFor({ state: 'detached' })
    assert.equal(await input.inputValue(), list)
    const lostMessage = panel.getByRole('alert')
    await lostMessage.waitFor()
    assert.match(await lostMessage.innerText(), locale === 'ru' ? /заново/ : /again/)
    assert.equal(frames.length, 2)
    assert(await page.evaluate((id) =>
      window.widgetEvents.some(([name, ticket]) => name === 'soundcloudClose' && ticket === id), lost))
    await submit.click()
    await frame.waitFor()
    await page.frameLocator('.scFrame').getByRole('button', { name: 'Widget fixture' }).waitFor()
    assert.notEqual(await page.evaluate(() => window.widgetTicket), lost)
    await page.evaluate(() => {
      window.holdStatus = true
      window.signalHost('window-suspended', false)
    })
    await page.waitForFunction(() => !!window.releaseStatus)
    await panel.locator('.scHeader button').click()
    await submit.click()
    await frame.waitFor()
    await page.frameLocator('.scFrame').getByRole('button', { name: 'Widget fixture' }).waitFor()
    await page.evaluate(async () => {
      window.releaseStatus(false)
      await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)))
    })
    assert.equal(await frame.count(), 1, 'An obsolete heartbeat cannot close the replacement widget')
    await page.evaluate(() => {
      window.expiredTicket = window.widgetTicket
      window.signalHost('service-ready', { base: location.origin + '/' })
    })
    await frame.waitFor({ state: 'detached' })
    await lostMessage.waitFor()
    assert.equal(await input.inputValue(), list)
    await submit.click()
    await frame.waitFor()
    await page.evaluate(() => window.signalHost('service-down', {}))
    await frame.waitFor({ state: 'detached' })
    await lostMessage.waitFor()
    await page.evaluate(() => window.signalHost('service-ready', { base: location.origin + '/' }))
    await submit.click()
    await frame.waitFor()
    await panel.locator('.scHeader button').click()
    await input.waitFor()
    assert.equal(await input.evaluate((el) => el === document.activeElement), true)
    await enter(input, 'https://soundcloud.com/test-account')
    await frame.waitFor()
    assert.equal(
      new URL(await frame.getAttribute('src')).searchParams.get('url'),
      'https://api.soundcloud.com/users/123',
    )
    await panel.locator('.scNetwork summary').click()
    await panel.locator('.scMore button').nth(2).click()
    await input.waitFor()
    assert((await calls()).some((c) => c[0] === 'open' && c[1] === 'soundcloudReposts'))
    await input.fill('Test')
    await panel.locator('select').selectOption('soundcloudPeople')
    await submit.click()
    assert((await calls()).some((c) => c[0] === 'open' && c[1] === 'soundcloudPeople'))
    await input.fill(list)
    await page.evaluate(() => {
      window.waiting = true
    })
    const beforeCancel = (await calls()).filter((c) => c[0] === 'soundcloud').length
    await submit.click()
    await page.waitForFunction(() => !!window.done)
    await panel.locator('.scForm > button').click()
    await page.evaluate(() => {
      window.waiting = false
      window.done()
    })
    assert((await calls()).some((c) => c[0] === 'soundcloudCancel'))
    assert.equal(
      (await calls()).filter((c) => c[0] === 'soundcloud').length,
      beforeCancel + 1,
      'Cancel must not submit another request',
    )
    await submit.waitFor()
    assert.equal(await frame.count(), 0)
    await page.evaluate(() => {
      window.done = null
      window.waiting = true
    })
    await submit.click()
    await page.waitForFunction(() => !!window.done)
    const pending = await page.evaluate(() => window.calls.findLast(([name]) => name === 'soundcloud')[2])
    await page.evaluate(() => {
      window.signalHost('service-down', {})
      window.signalHost('service-ready', { base: location.origin + '/' })
      window.waiting = false
      window.done()
    })
    await lostMessage.waitFor()
    assert((await calls()).some(([name, ticket]) => name === 'soundcloudCancel' && ticket === pending))
    assert.equal(await frame.count(), 0)
    assert.equal(await input.inputValue(), list)
    await submit.click()
    await frame.waitFor()
    await page.locator('.searchOptions [role="radio"]').first().click()
    await panel.waitFor({ state: 'detached' })
    await page.locator('.searchOptions [role="radio"]').filter({ hasText: 'SoundCloud' }).click()
    await input.waitFor()
    assert.equal(await input.inputValue(), '')
    assert.equal(await frame.count(), 0)
    const choose = async (label, english, scope = panel) =>
      scope.getByRole('button', { name: locale === 'ru' ? label : english, exact: true }).click()
    await panel.locator('.scNetwork summary').click()
    const diagnostics = panel.locator('.scTest')
    const assist = panel.locator('.scNetwork input[type=checkbox]').first()
    await page.evaluate(() => { window.holdCheck = true })
    await diagnostics.locator('button').click()
    await page.waitForFunction(() => !!window.releaseCheck)
    const previousCheck = await page.evaluate(() => window.widgetEvents.findLast((e) => e[0] === 'soundcloudCheck')[2])
    assert.ok(previousCheck)
    await assist.uncheck()
    await page.waitForFunction((id) =>
      window.widgetEvents.some(([name, ticket]) => name === 'soundcloudCancelCheck' && ticket === id), previousCheck)
    await diagnostics.locator('button').click()
    await diagnostics.locator('[role=status]').waitFor()
    await page.evaluate(() => window.releaseCheck())
    const nextCheck = await page.evaluate(() => window.widgetEvents.findLast((e) => e[0] === 'soundcloudCheck'))
    assert.notEqual(nextCheck[2], previousCheck)
    assert.equal(nextCheck[1], false)
    assert.doesNotMatch(await diagnostics.innerText(), /Запасной адрес|Alternate address/i)
    await assist.check()
    await page.evaluate(() => {
      window.releaseCheck = null
      window.holdCheck = true
    })
    await diagnostics.locator('button').click()
    await page.waitForFunction(() => !!window.releaseCheck)
    const stopped = await page.evaluate(() => window.widgetEvents.findLast((e) => e[0] === 'soundcloudCheck')[2])
    await choose('Отмена', 'Cancel', diagnostics)
    await page.waitForFunction((id) =>
      window.widgetEvents.some(([name, ticket]) => name === 'soundcloudCancelCheck' && ticket === id), stopped)
    await assist.uncheck()
    await diagnostics.locator('button').click()
    await diagnostics.locator('[role=status]').waitFor()
    await page.evaluate(async () => {
      window.releaseCheck()
      await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)))
    })
    assert.doesNotMatch(await diagnostics.innerText(), /Запасной адрес|Alternate address/i)
    await assist.check()
    await panel.locator('.scNetwork summary').click()
    console.log('PASS', locale, 'widget recovery, stale status and isolated network checks')
    const previous = (await calls()).length
    await panel.locator('.scShelf summary').click()
    await choose('Добавить ссылки', 'Add links')
    const modal = page.locator('dialog[open]')
    await modal.locator('input[type=file]').setInputFiles({
      name: 'my-links.json',
      mimeType: 'application/json',
      buffer: Buffer.from(
        JSON.stringify({
          likes: [
            { track: { permalink_url: track + '?si=discard' } },
            { track: { permalink_url: track + '?secret_token=removed' } },
          ],
          reposts: [{ playlist: { permalink_url: list } }],
          following: [{ permalink_url: 'https://soundcloud.com/test-account' }],
        }),
      ),
    })
    await modal.locator('.scPlan').waitFor()
    assert.equal(await modal.locator('.scPlan .scLinkLabel').count(), 3)
    assert.equal((await calls()).length, previous)
    assert.equal(await page.evaluate(() => window.fixture.soundCloudLinks), undefined)
    await modal.locator('.scTools:last-child button').last().click()
    await modal.waitFor({ state: 'hidden' })
    await page.waitForFunction(() => window.fixture.soundCloudLinks?.length === 3)
    assert.equal(
      await page.evaluate(() => JSON.stringify(window.fixture.soundCloudLinks).includes('?')),
      false,
    )
    await panel.locator('.scShelf select').selectOption('reposts')
    await panel.locator('.scShelf .scChoose').waitFor()
    assert.equal(await panel.locator('.scShelf .scChoose').count(), 1)
    assert.equal(await panel.locator('.scShelf .scChoose').getAttribute('title'), list)
    await panel.locator('.scLinkRow > .icon').first().click()
    await page.waitForFunction(() => window.fixture.soundCloudLinks?.length === 2)
    await choose('Вернуть ссылку', 'Restore link', panel.locator('.scShelf'))
    await page.waitForFunction(() => window.fixture.soundCloudLinks?.length === 3)
    await input.fill('Test recording')
    await panel.locator('.scForm select').selectOption('soundcloudSearch')
    assert.equal(await panel.locator('.scLocal .scChoose').count(), 1)
    assert.equal((await calls()).length, previous)
    assert.equal(await frame.count(), 0)
    await panel.locator('.scLocal .scChoose').click()
    await frame.waitFor()
    await choose('В моих ссылках', 'Saved links')
    await page.waitForFunction(() => window.fixture.soundCloudLinks?.length === 2)
    await choose('Сохранить ссылку', 'Save link')
    await page.waitForFunction(() => window.fixture.soundCloudLinks?.length === 3)
    await panel.locator('.scHeader button').click()
    await input.waitFor()
    await page.setViewportSize({ width: 380, height: 700 })
    await panel.locator('.scShelf summary').click()
    await panel.locator('.scShelf .scChoose').first().waitFor()
    assert.ok(await panel.evaluate((el) => el.scrollWidth <= el.clientWidth + 1))
    await page.setViewportSize({ width, height })
    console.log(
      'PASS ' +
        locale +
        ' local public bookmarks, preview, likes, reposts, author, undo, offline search and explicit play',
    )
    assert(!(await calls()).some((c) => c[0].includes('search')))
    assert(
      (await calls()).filter((c) => c[0] === 'soundcloud').every((c) => soundCloudLink(c[1])?.url === c[1]),
    )
    assert.deepEqual(errors, [])
    console.log(
      'PASS ' +
        locale +
        ' SoundCloud explicit public links, errors, isolated player, queue handover, cancel and navigation',
    )
    await page.close()
  }
} finally {
  await browser.close()
}
