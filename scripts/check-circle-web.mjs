import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'
import { testCloud } from '../cloud/test-helpers.mjs'
import { circleTracks, positionValue, playableSnapshot } from '../src/circleModel.mjs'

assert.deepEqual(
  circleTracks([
    { id: 1, seconds: 4.7 },
    { id: 2, file: 'private' },
    { id: 4, audio: 'path' },
    { id: 'invalid' },
    { id: 7, unavailable: true },
  ]),
  { valid: [{ id: '1', seconds: 4 }], omitted: 4 },
)
assert.equal(positionValue('12:34', 760), 754)
for (const invalid of ['1:61', '1:1', '1:02', 'x', '-1:00']) assert.equal(positionValue(invalid, 60), null)
assert.deepEqual(
  playableSnapshot([{ id: '1' }, { id: '1' }, { id: '2' }], [{ id: '1' }, { id: '2', unavailable: true }])
    .positions,
  [0, 1, -1],
)

function bridge({ language, id, privateMode }) {
  const account = { uid: id, name: 'Test' }
  const deviceId = 'a'.repeat(32)
  const track = { id: '56', title: 'Catalogue', artist: 'Test', seconds: 120 }
  const files = [{ id: 'private', file: 'private', title: 'Private', seconds: 60 }]
  const list = {
    kind: 'list',
    title: 'My selection',
    id: 'mine',
    tracks: [{ id: '57', title: 'Missing', seconds: 120 }, track, files[0], track],
  }
  const state = (window.fixture = {
    settings: { language, privateMode, originals: false, sounds: false, motion: false, updates: false },
    files,
    lists: [list],
    volume: 0,
    homeLayout: { start: 'files' },
  })
  window.requests = []
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen() {} },
    core: {
      async invoke(method, { name, args = [] } = {}) {
        switch (name) {
          case 'init':
            return location.origin + '/'
          case 'profileOpen':
            return { epoch: 9, name: 'Test', unowned: [], groups: {}, shared: [], people: [], account }
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite':
            Object.assign(state, structuredClone(args[0].value))
            return
          case 'account':
            return account
          case 'favorites':
            return [track]
          case 'chart':
            return []
          case 'playlists':
            return { items: [] }
          case 'device':
            return { name: 'Test', id: '' }
          case 'sharedTracks':
            return [track]
          case 'stream':
            window.played = args[0]
            return { url: location.origin + '/fixture.wav', tag: 'Silent test' }
          case 'cloud': {
            const r = args[0].request
            if (r.op === 'info') return { account, deviceId, devices: [] }
            if (r.op === 'status') return { connected: true, deviceId, cached: [], local: [] }
            if (r.op === 'files') return { files: [] }
            if (r.op === 'copies') return { backups: [] }
            if (r.op === 'state')
              return { revision: 3, data: { queue: [], position: 0, time: 0, playlists: [] } }
            if (r.op === 'owned') return []
            if (r.op === 'circle') {
              window.requests.push(r.entry.action)
              return window.privateCircle(r.entry)
            }
            return null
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
  args: ['--mute-audio', '--disable-background-networking'],
})
const cloud = await testCloud()
const errors = []
async function open(person, language = 'ru', privateMode = false, width = 1200) {
  const page = await browser.newPage({
    viewport: { width, height: 730 },
    serviceWorkers: 'block',
    reducedMotion: 'reduce',
  })
  page.setDefaultTimeout(7500)
  page.on('pageerror', (e) => {
    errors.push(e.message)
    console.error(e.message)
  })
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (ws) => ws.close())
  await page.exposeFunction('privateCircle', async (entry) =>
    cloud.api('/circle', 'POST', entry, person.token),
  )
  await page.addInitScript(bridge, { language, id: person.account.id, privateMode })
  await page.goto(origin)
  await page.locator('.shell').waitFor()
  await page.getByRole('button', { name: language === 'en' ? 'Settings' : 'Настройки', exact: true }).click()
  const wrap = page.locator('.circleContainer')
  await wrap.locator('summary').waitFor()
  assert.deepEqual(await page.evaluate(() => window.requests), [], 'Do not poll or share by default')
  await wrap.locator('summary').click()
  await wrap.locator('.circleTab').first().waitFor()
  return page
}
const btn = (page, name) => page.locator('.circle').getByRole('button', { name, exact: true })
const tab = (page, n) => page.locator('.circleTab').nth(n)
async function checkWidth(page) {
  const result = await page
    .locator('.circle')
    .evaluate((root) => ({ content: root.scrollWidth, box: root.clientWidth }))
  assert.ok(result.content <= result.box + 2, JSON.stringify(result))
}
try {
  const owner = await cloud.login('101')
  const guest = await cloud.login('202')
  const first = await open(owner)
  const second = await open(guest, 'en', false, 880)
  await tab(first, 1).click()
  await btn(first, 'Создать код на 15 минут').click()
  const code = await first.getByLabel('Код друга', { exact: true }).inputValue()
  await tab(second, 1).click()
  await second.getByLabel('Code from a friend').fill(code)
  await btn(second, 'Request access').click()
  await second.locator('.circleContacts').getByText('Pending').waitFor()
  assert.equal(await second.locator('.circleTab').count(), 2)
  await btn(first, 'Обновить ленту').click()
  await btn(first, 'Подтвердить').click()
  await tab(first, 2).click()
  const select = first.locator('.circleShare select')
  await select.nth(0).selectOption({ index: 1 })
  await select.nth(1).selectOption('playlist')
  await select.nth(2).selectOption('mine')
  await first
    .locator('.circlePreview')
    .getByText(/Пропущено · 1/)
    .waitFor()
  await first.getByLabel('Разрешить обсуждение').check()
  await btn(first, 'Поделиться с другом').click()
  await first.locator('button.circleItem').getByText('My selection').waitFor()
  await btn(second, 'Refresh feed').click()
  await tab(second, 0).click()
  await second.locator('button.circleItem').getByText('My selection').click()
  await btn(second, 'Play').click()
  await second.waitForFunction(() => window.played === '56')
  await btn(second, 'Copy available tracks').click()
  await second.waitForFunction(() => window.fixture.lists.length === 2)
  const tracks = await second.evaluate(() => window.fixture.lists[0].tracks)
  assert.deepEqual(
    tracks.map((t) => t.id),
    ['56', '56'],
  )
  await second.getByLabel('Min:sec').fill('0:44')
  await second.getByLabel('Comment', { exact: true }).fill('Private note to a contact')
  await btn(second, 'Post').click()
  await second
    .locator('.circleThread')
    .getByText(/Private note/)
    .waitFor()
  await checkWidth(second)
  await second.locator('.circleThread button.link').first().click()
  await second
    .locator('.circle')
    .getByText('This item is unavailable for your account.', { exact: true })
    .waitFor()
  await first.locator('button.circleItem').first().click()
  await first
    .locator('.circleThread')
    .getByText(/Private note/)
    .waitFor()
  await btn(first, 'Отозвать доступ').click()
  await btn(first, 'Подтвердить').click()
  await first.locator('.circleThread').waitFor({ state: 'detached' })
  await btn(second, 'Refresh feed').click()
  await second.locator('.circleThread').waitFor({ state: 'detached' })
  assert.equal(
    await second.evaluate(() => window.fixture.lists.length),
    2,
    'Personal copy survives revocation',
  )
  const privatePage = await open(owner, 'ru', true, 880)
  await privatePage
    .locator('.circle')
    .getByText(/В приватном режиме/)
    .waitFor()
  assert.equal(await privatePage.locator('.circleTab').count(), 2)
  await checkWidth(privatePage)
  assert.deepEqual(errors, [])
  console.log(
    'PASS real isolated HTTP/SQLite, two synthetic sessions, invitation, confirmation, excluded file, copy, comment, revocation and privacy',
  )
} finally {
  await browser.close()
  await cloud.close()
}
