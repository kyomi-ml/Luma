import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'
import { selectLanguage, tr } from '../src/uiText.mjs'

function bridge() {
  const language = new URLSearchParams(location.search).get('lang')
  const sample = new URLSearchParams(location.search).get('sample')
  const profile = { epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [] }
  const logged = location.search.includes('likes')
  if (logged) profile.account = { uid: '123', name: 'Sample' }
  const tracks = Array.from({ length: 2700 }, (_, i) => ({
    id: 'local-' + i,
    file: 'key-' + i,
    artist: 'Artist ' + i,
    title: 'Track ' + i,
    album: 'Album ' + i,
  }))
  tracks.at(-1).title = 'Кино'
  tracks.at(-2).artist = 'Кино'
  tracks.at(-3).title = 'Граница'
  const state = (window.fixture = {
    settings: {
      language,
      privateMode: location.search.includes('private'),
      sounds: false,
      updates: false,
      motion: false,
      // Old profiles may have pinned either source. Both must now be searched.
      searchSource: sample === 'unified' || !location.search.includes('online') ? 'На устройстве' : 'Яндекс',
      solid: true,
      autoplay: false,
      originals: false,
    },
    files: tracks,
    volume: 0,
    homeLayout: { start: 'lists' },
    lists: [{ id: 'one', kind: 'list', title: 'Переходы', tracks: [] }],
  })
  if (sample === 'literal') {
    state.files = ['Cat', 'C++', 'C++ Guide', 'Сочи'].map((title, i) => ({ ...tracks[i], title }))
  }
  if (sample === 'unified') {
    state.searchHistory = [{ text: 'Old private', source: 'На устройстве' }]
  }
  if (sample === 'ranked') {
    tracks[0].album = 'Кино'
    tracks[1].title = 'Кинотеатр'
    tracks[2].artist = 'Кино'
    state.fileTags = {
      'key-2': { patch: { artist: 'Changed' } },
      'key-3': { patch: { artist: 'Кино' } },
      'key-2699': { patch: { year: 2020 } },
    }
  }
  window.calls = []
  window.likeCalls = []
  window.refreshes = []
  let dispatch
  window.control = (data) => dispatch?.({ payload: { event: 'control', data } })
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: {
      listen(name, fn) {
        dispatch = fn
      },
    },
    core: {
      async invoke(method, { name, args }) {
        switch (name) {
          case 'init':
            return location.origin + '/'
          case 'profileOpen':
            return profile
          case 'account':
            return profile.account || null
          case 'playlists':
            return { items: [] }
          case 'favorites':
            window.refreshes.push(args[0])
            if (window.refreshes.length > 1)
              return new Promise((resolve) => {
                window.response = resolve
              })
            return [21, 22, 23].map((id) => ({ id: String(id), title: 'Fresh ' + id, artist: 'Test' }))
          case 'cancelFavorites':
            window.cancelled = args[0]
            return
          case 'like':
            window.likeCalls.push(args)
            if (window.likeCalls.length === 1) throw Error('Testing')
            return new Promise((resolve) => {
              window.finishLike = resolve
            })
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite':
            Object.assign(state, structuredClone(args[0].value))
            return
          case 'versions':
            return { albums: {}, tracks: {}, count: 0 }
          case 'device':
            return { id: '', name: 'Test' }
          case 'chart':
            return []
          case 'cloud':
            return { connected: false, cached: [], local: [] }
          case 'searchLocal':
            if (sample === 'ranked' && !args[0].cancel) {
              window.submitted = args[0].text
              return [2699, 2, 2698, 1, 0]
            }
            return tracks.flatMap((t, i) => (t.title === args[0].text ? [i] : []))
          case 'trackDetails':
          case 'album':
          case 'artist':
          case 'search':
            window.calls.push([name, ...args])
            if (name === 'search' && location.search.includes('online')) {
              if (args[0] === 'Early query' || (sample === 'unified' && args[0] === 'Кино'))
                await new Promise((ok) => {
                  window.resumeEarly = ok
                })
              if (args[0] === 'Track 2' && !args[1])
                await new Promise((ok) => {
                  window.resumeSearch = ok
                })
              if (args[0] === 'Граница' && !window.failOnce) {
                window.failOnce = true
                throw Error('Offline')
              }
              return {
                tracks: [{ id: '988', artist: 'Fixture', title: 'Result ' + args[0] }],
                albums: [],
                artists: [],
                playlists: [],
                episodes: [],
              }
            }
            if (name === 'search') return { tracks: [], albums: [], artists: [] }
            return { title: 'Example', tracks: [tracks[0]] }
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
  const page = await browser.newPage({
    viewport: { width: 1160, height: 756 },
    reducedMotion: 'reduce',
    serviceWorkers: 'block',
  })
  page.setDefaultTimeout(7500)
  const errors = []
  page.on('pageerror', (e) => {
    errors.push(e.message)
    console.error(e.message)
  })
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.addInitScript(bridge)
  const search = page.locator('.bar .search input')
  const menu = page.locator('.quickResults')
  const option = (value) => menu.locator('.quickRow').filter({ hasText: value }).first()
  const send = async (value) => {
    await search.fill(value)
    await search.press('Enter')
  }
  const activate = async () => {
    await page.keyboard.press('Control+k')
    await page.waitForFunction(() => document.activeElement?.matches('.bar .search input'))
  }
  const history = () => page.evaluate(() => window.fixture.searchHistory || [])
  for (const [sample, text, expected] of [
    ['literal', 'C++', [1, 2]],
    ['ranked', 'kino', [2699, 3, 2698, 1, 0]],
  ]) {
    await page.goto(origin + '/?lang=ru&sample=' + sample)
    await send(text)
    const matches = page.locator('main .track')
    await matches.first().waitFor()
    assert.deepEqual(await matches.evaluateAll((rows) => rows.map((row) => row.dataset.track)),
      expected.map((i) => 'local-' + i))
    assert.equal(await search.inputValue(), text)
    await page.waitForFunction((q) => window.fixture.searchHistory?.[0]?.text === q, text)
    if (sample === 'ranked') assert.equal(await page.evaluate(() => window.submitted), text)
    assert.deepEqual(await page.evaluate(() => window.calls), [['search', text, 0]])
  }
  console.log('PASS Enter keeps the submitted query, ranked personal tags and parallel catalog search')
  for (const lang of ['ru', 'en']) {
    selectLanguage(lang)
    await page.goto(origin + '/?lang=' + lang)
    await page.locator('.shell').waitFor()
    await activate()
    assert.ok(await search.evaluate((e) => document.activeElement === e))
    assert.equal(await menu.count(), 0, 'An empty search must not cover the page with a commands prompt')
    await search.fill('грнаица')
    await option('Граница').waitFor()
    await search.fill('rbyj')
    await option('Кино').waitFor()
    await search.fill('kino')
    await option('Кино').waitFor()
    await search.press('ArrowDown')
    assert.match(await menu.locator('[aria-selected="true"]').innerText(), /Кино/)
    await search.press('Escape')
    await menu.waitFor({ state: 'hidden' })
    assert.equal(await search.inputValue(), 'kino')
    await search.fill('Переходы')
    await option('Переходы').click()
    await menu.waitFor({ state: 'hidden' })
    await page.locator('main').getByText('Переходы', { exact: true }).first().waitFor()
    await send('Только здесь')
    await page.waitForFunction(() => window.fixture.searchHistory?.[0]?.text === 'Только здесь')
    await activate()
    await option('Только здесь').getByRole('button').click()
    await page.waitForFunction(() => window.fixture.searchHistory?.length === 0)
    assert.deepEqual(await page.evaluate(() => window.calls.splice(0)), [['search', 'Только здесь', 0]])
    await send('https://unrelated.example/abc?secret=redacted')
    assert.deepEqual(await page.evaluate(() => window.calls), [])
    assert.deepEqual(await history(), [])
    const modal = page.locator('dialog[open]')
    for (const [url, provider] of [
      ['https://open.spotify.com/playlist/playlist123?si=discard', 'Spotify'],
      ['https://music.apple.com/ru/playlist/example/pl.123', 'Apple Music'],
      ['https://music.youtube.com/playlist?list=PLabc123', 'YouTube Music'],
      ['https://vk.com/music/playlist/-555_888_abcdef', 'VK'],
    ]) {
      await send(url)
      await modal.locator('.ptFile').waitFor()
      assert.ok((await modal.locator('.ptGuide').innerText()).includes(provider))
      assert.ok(!(await modal.innerText()).includes(url))
      assert.equal(await search.inputValue(), '')
      await page.keyboard.press('Escape')
      await modal.waitFor({ state: 'hidden' })
    }
    assert.deepEqual(await page.evaluate(() => window.calls), [])
    assert.deepEqual(await history(), [])
    await send('https://music.yandex.ru/album/345/track/27?from=link')
    await page.waitForFunction(() => window.calls.length === 1)
    assert.deepEqual(await page.evaluate(() => window.calls), [['trackDetails', '27']])
    await search.fill('> ' + tr('Бас'))
    await option(tr('Бас')).waitFor()
    await search.press('Enter')
    await search.fill('> ' + tr('Вернуть прежний звук'))
    await option(tr('Вернуть прежний звук')).waitFor()
    await search.press('Enter')
    await search.fill('> ' + tr('Таймер на 30 минут'))
    await search.press('Enter')
    await search.fill('> ' + tr('Выключить таймер'))
    await option(tr('Выключить таймер')).waitFor()
    await search.press('Enter')
    await search.fill('> ' + tr('Эквалайзер'))
    await search.press('Enter')
    await page
      .locator('.prefsNav nav [aria-current="page"]')
      .getByText(tr('Эквалайзер'), { exact: true })
      .or(page.locator('.prefsNav nav [aria-current="page"]').filter({ hasText: tr('Эквалайзер') }))
      .first()
      .waitFor()
    await page.setViewportSize({ width: 840, height: 640 })
    await activate()
    await search.fill('> ')
    await menu.waitFor()
    const box = await menu.boundingBox()
    assert.ok(box.x >= 0 && box.x + box.width <= 840 && box.y + box.height < 640)
    await page.mouse.click(12, 620)
    await menu.waitFor({ state: 'hidden' })
    assert.deepEqual(await history(), [])
    await page.goto(origin + '/?lang=' + lang + '&private')
    await page.locator('.shell').waitFor()
    await send('Приватный запрос')
    await page.locator('.searchOptions').waitFor()
    await page.waitForTimeout(500)
    assert.deepEqual(await history(), [])
    assert.deepEqual(await page.evaluate(() => window.calls), [])
    await page.setViewportSize({ width: 1160, height: 756 })
    console.log('PASS', lang, 'worker, command mixer, profiles, timer, privacy and safe links')
  }
  await page.goto(origin + '/?lang=ru&likes&online')
  await page.locator('.shell').waitFor()
  await activate()
  await search.fill('Early query')
  await page.waitForFunction(() => !!window.resumeEarly)
  await search.fill('New')
  await search.fill('Newest')
  await page.evaluate(() => window.resumeEarly())
  await option('Result Newest').waitFor()
  assert.equal(await option('Result Early query').count(), 0)
  assert.deepEqual(await page.evaluate(() => window.calls.map((x) => x[1])), ['Early query', 'Newest'])
  assert.deepEqual(await history(), [], 'Viewing suggestions is not search history')
  await search.press('Enter')
  await page.locator('.searchOptions').waitFor()
  await page.waitForFunction(() => window.fixture.searchHistory?.[0]?.text === 'Newest')
  assert.equal(await page.evaluate(() => window.calls.length), 2, 'Enter should reuse this search')
  await activate()
  for (const text of [
    '> Test',
    'Bearer placeholder',
    'https://example.com/example/title',
    'example.com',
    'Cookie: example=test',
  ]) {
    await search.fill(text)
    await page.waitForTimeout(510)
  }
  assert.equal(await page.evaluate(() => window.calls.length), 2)
  await search.fill('Close immediately')
  await search.press('Escape')
  await page.waitForTimeout(520)
  assert.equal(await page.evaluate(() => window.calls.length), 2)
  await page.goto(origin + '/?lang=ru&likes&online&private')
  await page.locator('.shell').waitFor()
  await activate()
  await search.fill('Private input')
  await page.waitForTimeout(560)
  assert.deepEqual(await page.evaluate(() => window.calls), [])
  await search.press('Enter')
  await page.locator('.searchOptions').waitFor()
  assert.deepEqual(await page.evaluate(() => window.calls), [])
  console.log('PASS delayed results, history, privacy and exclusions')
  await page.goto(origin + '/?lang=ru&likes&online&sample=unified')
  await page.locator('.shell').waitFor()
  await activate()
  await option('Old private').click()
  await page.locator('.searchOptions').waitFor()
  assert.deepEqual(await page.evaluate(() => window.calls), [])
  await search.fill('Кино')
  await page.waitForFunction(() => !!window.resumeEarly)
  await option('Кино').waitFor()
  await search.press('ArrowDown')
  await search.press('ArrowDown')
  const selected = menu.getByRole('option', { selected: true })
  const chosen = await selected.innerText()
  await page.evaluate(() => window.resumeEarly())
  await option('Result Кино').waitFor()
  assert.equal(await selected.innerText(), chosen, 'Arriving predictions must not steal keyboard selection')
  assert.equal(await menu.locator('.quickSection').getByText('Яндекс Музыка').count(), 0)
  await search.press('Escape')
  await search.press('Enter')
  const visible = page.locator('main .track')
  await visible.nth(1).waitFor()
  assert.deepEqual(await visible.evaluateAll((rows) => rows.map((row) => row.dataset.track)), ['local-2699', '988'])
  assert.deepEqual(await page.evaluate(() => window.calls), [['search', 'Кино', 0]])
  assert.equal(await page.locator('main').getByRole('radiogroup', { name: 'Источник' }).count(), 0)
  await send('Граница')
  const error = page.locator('main').getByRole('alert')
  await error.waitFor()
  await visible.filter({ hasText: 'Граница' }).waitFor()
  assert.equal(await visible.count(), 1)
  await error.getByRole('button', { name: 'Повторить' }).click()
  await visible.nth(1).waitFor()
  assert.deepEqual(await visible.evaluateAll((rows) => rows.map((row) => row.dataset.track)), ['local-2697', '988'])
  await send('Track 2')
  await page.waitForFunction(() => !!window.resumeSearch)
  await visible.filter({ hasText: 'Track 2' }).waitFor()
  assert.equal(await visible.count(), 1, 'Local results must be usable while the catalog is pending')
  await send('Track 3')
  await visible.filter({ hasText: 'Result Track 3' }).waitFor()
  await page.evaluate(() => window.resumeSearch())
  await page.waitForFunction(() => document.querySelectorAll('main .track').length === 2)
  assert.equal(await visible.filter({ hasText: 'Result Track 2' }).count(), 0)
  await page.getByRole('button', { name: 'Следующая страница', exact: true }).click()
  await page.waitForFunction(() => window.calls.at(-1)?.[2] === 1)
  await visible.filter({ hasText: 'Result Track 3' }).waitFor()
  assert.equal(await visible.count(), 1, 'Local matches do not repeat on another page')
  await page.locator('main').getByRole('radio', { name: 'Треки', exact: true }).waitFor()
  await send('Переходы')
  await page.locator('main').getByRole('radio', { name: 'Плейлисты', exact: true }).click()
  await page.locator('main .gridArt button').getByText('Переходы', { exact: true }).click()
  await page.locator('main h1').filter({ hasText: 'Переходы' }).waitFor()
  console.log('PASS combined suggestions and results, keyboard continuity, old history, playlist search and retry')
  await page.goto(origin + '/?lang=ru&likes')
  await page.locator('.shell').waitFor()
  await page.locator('aside').getByRole('radio', { name: 'Мне нравится', exact: true }).click()
  const main = page.locator('main')
  const rows = main.locator('.track')
  await rows.nth(2).waitFor()
  assert.equal(await rows.first().getAttribute('data-track'), '21')
  await main.getByRole('button', { name: 'Сначала новые' }).click()
  assert.equal(await rows.first().getAttribute('data-track'), '23')
  await page.waitForFunction(() => window.fixture.settings.oldestLikes)
  await main.getByRole('button', { name: 'Обновить любимые треки' }).click()
  await main.getByRole('button', { name: 'Отменить обновление' }).click()
  await page.waitForFunction(() => window.cancelled && window.cancelled === window.refreshes.at(-1))
  await page.evaluate(() => window.response([]))
  await rows.first().getByRole('button', { name: 'Убрать лайк' }).click()
  const retry = main.getByRole('alert').filter({ hasText: 'Fresh 23' })
  await retry.getByRole('button', { name: 'Повторить' }).click()
  await page.waitForFunction(() => window.likeCalls.length === 2)
  assert.equal(await rows.count(), 2)
  await page.evaluate(() => window.finishLike())
  await retry.waitFor({ state: 'detached' })
  assert.deepEqual(await page.evaluate(() => window.likeCalls), [
    ['23', false],
    ['23', false],
  ])
  assert.equal(await rows.first().getAttribute('data-track'), '22')
  console.log('PASS oldest order, cancelled refresh, optimistic like removal, failure and retry')
  assert.deepEqual(errors, [])
} finally {
  await browser.close()
}
