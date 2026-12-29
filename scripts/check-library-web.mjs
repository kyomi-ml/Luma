// Run after the Vite build. Requests stay inside this browser context.
import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'
import { silence } from '../cloud/test-helpers.mjs'

function installBridge() {
  const params = new URLSearchParams(location.search)
  const n = Number(params.get('n')) || 12
  const files = Array.from({ length: n }, (_, i) => ({
    id: 'local-' + i, file: 'key-' + i, title: 'Track ' + i,
    artist: 'Artist ' + (i % 8), album: 'Album ' + Math.floor(i / 4), seconds: 20,
  }))
  const profile = { epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [] }
  if (params.has('saved')) profile.account = { uid: '1234', name: 'Test' }
  const legacyTrack = (key) => {
    const digest = key.repeat(64)
    return { id: 'personal-' + digest, file: 'cloud-' + digest, digest, title: 'Private ' + key, artist: 'Test', seconds: 20 }
  }
  files[0].digest = 'a'.repeat(64)
  const mixed = [legacyTrack('a'), legacyTrack('b'), files[1], legacyTrack('a')]
  profile.shared = [
    { owner: '123', by: 'Owner', id: 'one', title: 'Shared', tracks: mixed },
    { owner: '123', by: 'Owner', id: 'two', title: 'Missing', tracks: [legacyTrack('b')] },
  ]
  const state = window.fixture = {
    settings: { sounds: false, updates: false, autoplay: false, originals: false, motion: false, solid: true, privateMode: params.has('private') },
    homeLayout: { start: 'lists' }, volume: 0, files,
  }
  window.catalogQueries = []
  if (params.has('owner')) state.lists = [{ kind: 'list', id: 'my', title: 'My list', tracks: mixed }]
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen() {} },
    core: {
      async invoke(method, { name, args }) {
        switch (name) {
          case 'init': return location.origin + '/'
          case 'profileOpen': return profile
          case 'storageRead': return structuredClone(state)
          case 'storageWrite': Object.assign(state, structuredClone(args[0].value)); return
          case 'versions': return { albums: {}, tracks: {}, count: 0 }
          case 'chart': return []
          case 'device': return { id: '', name: 'Test' }
          case 'account': return profile.account ?? null
          case 'playlists': return { items: [] }
          case 'favorites': return []
          case 'savedCopies':
            return params.has('saved') ? [
              { id: 'a'.repeat(64), title: 'Duplicate', artist: 'Test', seconds: 20 },
              { id: 'b'.repeat(64), title: 'Offline', artist: 'Test', seconds: 20 },
              { id: 'c'.repeat(64) },
            ] : []
          case 'ownedFiles': return files.map((t) => t.file)
          case 'cloud':
          case 'yandexFiles':
          case 'upload':
            sessionStorage.unexpected = name
            throw Error('Unexpected online operation')
          case 'libraryChoose':
            window.folderRequest = args[0]
            return null
          case 'pick':
            return [{ id: 'local-new', file: 'new', title: 'Unlisted', artist: 'Sample', seconds: 15 }]
          case 'playlistImport':
            return { title: 'Example', keys: (params.has('long') ? [9,0,1,0,2,3,4,5,6] : [0, 1, 0, 2]).map((i) => files[i].file), skipped: 0 }
          case 'search':
            window.catalogQueries.push(args[0])
            return { tracks: [], artists: [], albums: [] }
          case 'searchLocal':
            await new Promise((resolve) => setTimeout(resolve, 160))
            return files.flatMap((t, i) => t.title.includes(args[0].text) ? [i] : [])
          default: return null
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
  const page = await browser.newPage({ viewport: { width: 1370, height: 840 }, reducedMotion: 'reduce', serviceWorkers: 'block' })
  page.setDefaultTimeout(7500)
  const errors = []
  page.on('pageerror', (e) => {
    console.error(e.message)
    errors.push(e.message)
  })
  await page.route('**/*', serve)
  const wave = silence(20 * 88200 + 44)
  await page.route(origin + '/files/key-*', (route) => route.fulfill({ contentType: 'audio/wav', body: wave }))
  await page.route(origin + '/files/cloud-*', (route) =>
    route.fulfill({ contentType: 'audio/wav', body: wave }))
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.addInitScript(installBridge)
  const main = page.locator('main')
  const rows = main.locator('.track')
  const input = page.getByPlaceholder('Поиск музыки')
  const button = (name, root = page) => root.getByRole('button', { name, exact: true })
  const radio = (name) => page.getByRole('radio', { name, exact: true })
  const open = async (q = '') => {
    await page.goto(origin + '/?' + q)
    await page.locator('.shell').waitFor()
    await main.getByRole('heading', { name: 'Медиатека', exact: true }).waitFor()
    assert.ok(await radio('Списки').isChecked(), 'Legacy lists preference opens Library → Lists')
    assert.equal(await page.locator('aside .libraryTabs').getByRole('radio', { name: 'Плейлисты', exact: true }).count(), 0)
  }
  const search = async (text) => {
    await input.fill(text)
    await input.press('Enter')
    await main.locator('.searchOptions').waitFor()
  }
  await open()
  await search('Track 2')
  await rows.first().waitFor()
  assert.deepEqual(await page.evaluate(() => window.catalogQueries), ['Track 2'])
  await button('Очистить').click()
  assert.equal(await radio('Яндекс').count(), 0)
  await button('Назад').click()
  await page.waitForFunction(() => document.querySelector('.search input')?.value === 'Track 2')
  assert.deepEqual(await page.evaluate(() => window.catalogQueries), ['Track 2', 'Track 2'])
  assert.equal(await radio('На устройстве').count(), 0)
  await button('Вперёд').click()
  await page.waitForFunction(() => document.querySelector('.search input')?.value === '')
  await button('Назад').click()
  await rows.first().waitFor()
  await page.waitForFunction(() => window.catalogQueries.length === 3)
  assert.deepEqual(await page.evaluate(() => window.catalogQueries), ['Track 2', 'Track 2', 'Track 2'])
  console.log('PASS unified search, forward/back and original input')
  const addLocal = main.locator('.localSearchAdd')
  await open()
  await search('Unlisted')
  await button('Добавить файлы', addLocal).click()
  await page.waitForFunction(() => window.fixture.files[0]?.file === 'new')
  await main.locator('[data-track="local-new"]').first().waitFor()
  await open('private')
  await search('Unlisted')
  await button('Добавить папку', addLocal).click()
  await page.waitForFunction(() => window.folderRequest?.mode === 'add')
  assert.deepEqual(await page.evaluate(() => window.catalogQueries), [])
  console.log('PASS missing tracks can be added from a file or folder, including in private mode')
  for (const n of [1499, 1500]) {
    await open('private&n=' + n)
    await search('Track')
    await rows.first().waitFor()
    await input.press('ArrowDown')
    await page.keyboard.press('End')
    const last = main.locator('[data-slot="' + (n - 1) + '"]')
    await last.waitFor()
    const artist = 'Artist ' + ((n - 1) % 8)
    await button(artist, last).click()
    await main.getByRole('heading', { name: artist, exact: true }).waitFor()
    await button('Назад').click()
    await rows.first().waitFor()
    await page.waitForFunction((slot) => document.activeElement?.closest('[data-slot]')?.dataset.slot === slot, String(n-1))
    assert.ok(await last.evaluate((el) => {
      const {top, bottom} = el.closest('main').getBoundingClientRect()
      return el.getBoundingClientRect().top >= top && el.getBoundingClientRect().bottom <= bottom + 1
    }), 'Returning from an artist restores the last visible row')
    assert.deepEqual(await page.evaluate(() => window.catalogQueries), [])
    console.log('PASS local search focus and scroll after returning from an artist', n)
  }
  const saved = page.locator('aside .saved button').first()
  const importList = async (q = '') => {
    await open(q)
    await button('Импорт плейлиста').click()
    await saved.click()
    await rows.first().waitFor()
  }
  const titles = () => rows.locator('.title').allTextContents()
  await importList()
  await radio('Мои файлы').click()
  await button('Ещё', rows.nth(3)).click()
  await button('В плейлист').click()
  await button('Example', page.locator('dialog')).click()
  await saved.click()
  assert.deepEqual(await titles(), ['Track 0', 'Track 1', 'Track 0', 'Track 2', 'Track 3'])
  await button('Ещё', rows.nth(2)).click()
  await button('Убрать из плейлиста').click()
  assert.deepEqual(await titles(), ['Track 0', 'Track 1', 'Track 2', 'Track 3'])
  await importList('long')
  const filter = main.getByPlaceholder('Фильтр')
  await filter.fill('Track 0')
  await button('Ещё', rows.nth(1)).click()
  await button('Убрать из плейлиста').click()
  await page.waitForFunction(() => window.fixture.lists?.[0]?.tracks?.length < 9)
  assert.deepEqual(await page.evaluate(() => window.fixture.lists[0].tracks.map((t) => t.file)), ['key-9','key-0','key-1','key-2','key-3','key-4','key-5','key-6'])
  console.log('PASS editing an imported playlist preserves unrelated occurrences')
  await importList()
  await rows.first().locator('.artButton').click()
  await page.locator('.mainPlay[aria-label="Пауза"]').waitFor()
  assert.equal(await main.locator('.track.selected').count(), 1)
  await rows.nth(2).locator('.artButton').click()
  await page.waitForFunction(() => window.fixture.position === 2)
  assert.equal(await main.locator('.track.selected').count(), 1)
  assert.equal(await rows.nth(2).evaluate((row) => row.classList.contains('selected')), true)
  await button('Следующий').click()
  await page.waitForFunction(() => window.fixture.position === 3)
  assert.equal(await main.locator('.track.selected .title').innerText(), 'Track 2')
  console.log('PASS selecting a repeated track and advancing from that occurrence')
  await open()
  await main.locator('.publicLists button').first().click()
  await rows.first().waitFor()
  assert.deepEqual(await titles(), ['Track 0', 'Private b', 'Track 1', 'Track 0'])
  assert.match(await rows.nth(1).innerText(), /Нет доступа/)
  assert.equal(await rows.nth(1).locator('.artButton').count(), 0)
  await rows.nth(2).locator('.artButton').click()
  await page.waitForFunction(() => window.fixture.position === 1)
  assert.deepEqual(await page.evaluate(() => window.fixture.queue.map((t) => t.file)), ['key-0','key-1','key-0'])
  await button('Скопировать доступные').click()
  await page.waitForFunction(() => window.fixture.lists?.length === 1)
  assert.deepEqual(await page.evaluate(() => window.fixture.lists[0].tracks.map((t) => t.file)), ['key-0','key-1','key-0'])
  await open()
  await main.locator('.publicLists button').nth(1).click()
  assert.ok(await button('Скопировать доступные').isDisabled())
  assert.ok(await button('Слушать', main).isDisabled())
  await open('saved')
  await main.locator('.publicLists button').nth(1).click()
  await rows.first().locator('.artButton').waitFor()
  await button('Сохранить копию').click()
  await page.waitForFunction(() => window.fixture.lists?.length === 1)
  assert.deepEqual(await page.evaluate(() => window.fixture.lists[0].tracks.map((t) => t.file)), ['cloud-' + 'b'.repeat(64)])
  await radio('Мои файлы').click()
  await button('Ещё', rows.nth(1)).click()
  await button('В плейлист').waitFor()
  assert.equal(await button('Слушать офлайн-копию').count(), 0)
  await page.keyboard.press('Escape')
  // The original is still indexed, but its drive is disconnected.
  await page.route(origin + '/files/key-0', (route) => route.fulfill({ status: 404 }))
  const alternate = 'cloud-' + 'a'.repeat(64)
  await button('Ещё', rows.first()).click()
  await Promise.all([
    page.waitForRequest(origin + '/files/' + alternate),
    button('Слушать офлайн-копию').click(),
  ])
  await page.locator('.mainPlay[aria-label="Пауза"]').waitFor()
  await page.waitForFunction((key) => window.fixture.queue?.[0]?.file === key, alternate)
  assert.equal(await page.evaluate(() => window.fixture.files[0].file), 'key-0')
  console.log('PASS matching offline copy plays independently of a disconnected original')
  await open('saved&private')
  await radio('Мои файлы').click()
  const offline = rows.filter({ hasText: 'Offline' })
  await offline.waitFor()
  assert.equal(await rows.count(), 14)
  assert.ok(!(await titles()).includes('Duplicate'))
  assert.ok((await titles()).includes('Офлайн-копия cccccccc'))
  await button('Ещё', offline).click()
  await button('В плейлист').waitFor()
  assert.equal(await button('Убрать из медиатеки').count(), 0)
  assert.equal(await button('Слушать офлайн-копию').count(), 0)
  await page.keyboard.press('Escape')
  await offline.locator('.artButton').click()
  await page.locator('.mainPlay[aria-label="Пауза"]').waitFor()
  await search('Offline')
  await offline.waitFor()
  assert.deepEqual(await titles(), ['Offline'])
  assert.equal(await page.evaluate(() => window.fixture.files.length), 12, 'Private copies stay outside the device library')
  assert.deepEqual(await page.evaluate(() => window.catalogQueries), [])
  console.log('PASS saved copies in My files, duplicate suppression, fallback labels, playback and private search')
  await open('owner')
  await saved.click()
  await button('Доступ к плейлисту').click()
  assert.match(await page.locator('dialog').innerText(), /Без локальной копии · 1/)
  assert.equal(await page.evaluate(() => sessionStorage.unexpected), undefined)
  console.log('PASS Library → Lists, local sharing, saved copies and unavailable legacy recordings')
  assert.deepEqual(errors, [])
} finally {
  await browser.close()
}
