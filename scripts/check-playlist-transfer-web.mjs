// Run against a Vite build. All files, hosts and accounts below are synthetic.
import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'
import { planBatch, unmatchedText } from '../src/playlistTransferModel.mjs'
import { parsePlaylist } from '../src/playlistImport.mjs'
import { portableDocument, publicPlaylist } from '../src/playlistDocuments.mjs'
import { documentSource } from '../src/playlistWorker.mjs'
import { parseYandexPlaylistLink } from '../src/yandexPlaylistLink.mjs'

const publicNames = publicPlaylist({
  title: 'Sample',
  tracks: [{ title: 'A/B', artist: 'CC/DD' }, { title: 'https://example.test/recording' }],
})
assert.deepEqual(publicNames.rows, [{ title: 'A/B', artist: 'CC/DD', album: '', position: 0 }])
assert.equal(publicNames.skipped, 1)
const link = 'https://music.yandex.ru/users/12345/playlists/300'
assert.deepEqual(parseYandexPlaylistLink(link + '?from=sample#x'), { uid: '12345', id: '300', url: link })
assert.equal(parseYandexPlaylistLink('https://music.yandex.ru/playlists/12345:300')?.url, link)
for (const value of [
  'http://music.yandex.ru/users/123/playlists/4',
  link + '/hidden',
  link.replace('12345', 'username'),
  link.replace('.ru', '.ru.evil.test'),
  link.replace('12345', '0'),
  link.replace('12345', '..'),
  link.replace('music.', 'a@music.'),
  link.replace('/users/', '/a/../users/'),
  link.replace('12345', '%31'),
  link.replace('300', '3'.repeat(19)),
]) {
  assert.equal(parseYandexPlaylistLink(value), null)
}
for (const kind of ['playlist-json', 'playlist-csv']) {
  const opaque = {
    title: 'Line "Two", 3',
    version: 'Live',
    artist: 'Field',
    album: 'Collection',
    seconds: 95,
    file: 'opaque-key',
    id: 'recording-id',
    cover: 'https://example.test/a',
    notes: 'private',
    token: 'secret',
  }
  const source = documentSource({
    title: 'Sample',
    folder: 'not exported',
    tracks: [
      opaque,
      { title: '+Formula', artist: '@artist', album: '-123' },
      { title: 'C:\\Music\\Track.mp3' },
      { title: 'https://example.test/music' },
      { title: 'opaque-key', file: 'opaque-key' },
      opaque,
    ],
  })
  const { text, bytes, count } = portableDocument(source, kind)
  assert.equal(bytes, Buffer.byteLength(text))
  assert.equal(count, 3)
  assert.doesNotMatch(text, /opaque|private|recording-id|secret|example\.test|Music\\|exported/)
  const parsed = parsePlaylist(text, kind === 'playlist-json' ? 'list.json' : 'list.csv')
  assert.equal(parsed.rows.length, 3)
  assert.equal(parsed.title, 'Sample')
  assert.equal(parsed.rows[0].title, 'Line "Two", 3 (Live)')
  assert.deepEqual(parsed.rows[0], parsed.rows[2])
  assert.equal(parsed.rows[0].duration, 95)
  const band = { artist: 'AC/DC', title: 'Example' }
  const doc = documentSource({ title: 'Check', tracks: [band, { artist:'Music/Files', title:'Example' }] })
  const copy = portableDocument(doc,kind)
  assert.doesNotMatch(copy.text,/Music|Files/)
  const round = parsePlaylist(copy.text,kind === 'playlist-json' ? 'list.json' : 'list.csv')
  assert.equal(round.rows[0].artist,'AC/DC')
  if (kind === 'playlist-csv') assert.match(text, /"'\+Formula","'@artist","'-123"/)
}
console.log('PASS public link validation and portable JSON/CSV round trips without paths or IDs')

const many = Array.from({ length: 50_000 }, (_, i) => ({
  row: { query: 'Artist ' + (i % 25) },
  track: null,
  candidates: [],
}))
const batch = planBatch(many)
assert.equal(batch.groups.length, 20)
assert.equal(batch.groups[0].indices.length, 2000)
batch.groups.forEach(({ indices }, i) =>
  indices.forEach((index) => {
    many[index].attempt = i + 1
  }),
)
assert.equal(planBatch(many).groups.length, 5)
many.forEach((entry) => {
  entry.attempt ||= 21
})
for (const index of batch.groups[0].indices) many[index].track = { id: 'one' }
for (const index of batch.groups[1].indices) many[index].excluded = true
for (const index of batch.groups[2].indices) many[index].candidates = [{ id: 'two' }]
assert.equal(planBatch(many).groups[0].query, 'Artist 3')
assert.equal(unmatchedText(many.slice(0, 4)), '3. Artist 2\n4. Artist 3')
console.log('PASS 50,000 rows, 20 unique queries, stable retries and explicit exclusions')

function installBridge() {
  const params = new URLSearchParams(location.search)
  window.liveImports = 0
  window.Worker = class extends window.Worker {
    constructor(url, options) {
      super(url, options)
      this.playlist = String(url).includes('playlistTransfer.worker')
      if (this.playlist) window.liveImports++
    }
    postMessage(...args) {
      if (!this.playlist || !window.holdWorker) super.postMessage(...args)
    }
    terminate() {
      if (this.playlist) window.liveImports--
      super.terminate()
    }
  }
  const account =
    params.has('online') || params.has('offline')
      ? { uid: '123', name: 'Test', offline: params.has('offline') }
      : null
  const files = ['Polar', 'Glass', 'Glass', 'Cove'].map((title, i) => ({
    id: 'local-' + i,
    file: 'key-' + i,
    title,
    artist: 'Field',
    album: 'Set ' + i,
    seconds: 90 + i,
  }))
  if (params.has('extra'))
    files.push({ id: 'local-4', file: 'key-4', title: 'Signal', artist: 'Field', seconds: 94 })
  if (params.has('editions')) {
    for (const [i, flag] of [true, false].entries())
      files.push({ id: 'edition-' + i, file: 'edition-' + i, title: 'Edition', artist: 'Field', explicit: flag, live: flag })
  }
  const fixture = (window.fixture = {
    settings: {
      sounds: false,
      updates: false,
      autoplay: false,
      originals: false,
      motion: false,
      language: params.has('en') ? 'en' : 'ru',
    },
    volume: 0,
    homeLayout: { start: 'lists' },
    files,
    lists: [{ kind: 'list', title: 'Keep', shared: true, id: 'kept', tracks: [files[3]] }],
  })
  const restored = sessionStorage.getItem('mock-playlists')
  if (restored) {
    fixture.lists = JSON.parse(restored)
    sessionStorage.removeItem('mock-playlists')
  }
  window.queries = []
  window.native = []
  window.documents = []
  window.playlists = []
  window.writeCount = 0
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen() {} },
    core: {
      async invoke(method, { name, args }) {
        switch (name) {
          case 'init':
            return location.origin + '/'
          case 'profileOpen':
            return { account, epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [] }
          case 'account':
            return account
          case 'storageRead':
            return structuredClone(fixture)
          case 'storageWrite': {
            if (args[0].value?.lists) {
              window.writeCount++
              if (window.rejectSave) throw new Error('test write refused')
              if (window.delaySave)
                await new Promise((resolve) => {
                  window.resumeSave = resolve
                })
            }
            Object.assign(fixture, structuredClone(args[0].value))
            return
          }
          case 'saveDocument':
            window.documents.push(args[0])
            return !window.cancelSave
          case 'playlist': {
            window.playlists.push(args)
            if (window.deny) throw new Error('test access denied')
            const track = { id: '713', title: 'Cloud', version: 'Studio', artist: 'Sky', seconds: 100 }
            return {
              title: 'Cloud list',
              count: 4,
              tracks: [track, { id: '715', title: 'Archived', artist: 'Sky', unavailable: true }, track],
            }
          }
          case 'versions':
            return { albums: {}, tracks: {}, count: 0 }
          case 'chart':
            return []
          case 'favorites':
            return [{ id: 'liked', title: 'Saved', artist: 'North', seconds: 120 }]
          case 'playlists':
            return { items: [] }
          case 'device':
            return { id: '', name: 'Test' }
          case 'cloud':
            return { connected: false, cached: [], local: [] }
          case 'playlistImport':
          case 'playlistExport':
            window.native.push(name)
            if (name === 'playlistImport' && window.nativeData) return structuredClone(window.nativeData)
            if (name === 'playlistImport' && window.holdImport) {
              await new Promise((resolve) => {
                window.resumeImport = resolve
              })
              return { title: 'Detached', keys: ['key-0'], skipped: 0 }
            }
            return null
          case 'search': {
            const query = args[0]
            window.queries.push({ args, time: performance.now() })
            if (query === 'Sky Delay')
              await new Promise((resolve) => {
                window.finish = resolve
              })
            if (query === 'Sky Retry' && !window.recovered) throw new Error('test transient failure')
            const title = query.replace(/^Sky /, '')
            if (title === 'Edition')
              return {
                tracks: ['Live', 'Acoustic'].map((version) => ({
                  id: version.toLowerCase(),
                  version,
                  title,
                  artist: 'Sky',
                  seconds: 120,
                })),
              }
            return {
              tracks: [{ id: 'remote-' + title, title, artist: 'Sky', seconds: 120 }],
              artists: [],
              albums: [],
            }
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
try {
  const page = await browser.newPage({
    viewport: { width: 870, height: 600 },
    reducedMotion: 'reduce',
    serviceWorkers: 'block',
  })
  page.setDefaultTimeout(6800)
  const errors = []
  page.on('pageerror', (error) => {
    errors.push(error.message)
    console.error(error.message)
  })
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.addInitScript(installBridge)
  const dialog = page.locator('dialog[open]')
  const button = (name, root = dialog) => root.getByRole('button', { name, exact: true })
  const radio = (name) => dialog.getByRole('radio', { name, exact: true })
  const step = (step) => dialog.locator('[data-step="' + step + '"]').waitFor()
  const rows = dialog.locator('.ptRow')
  const ids = () => page.evaluate(() => window.queries.map(({ args }) => args))
  const upload = (name, text) =>
    dialog.locator('input[type=file]').setInputFiles({
      name,
      mimeType: 'text/plain',
      buffer: Buffer.isBuffer(text) ? text : Buffer.from(text),
    })
  const assertFit = async (label) => {
    const size = await dialog.evaluate((el) => [
      el.scrollWidth - el.clientWidth,
      el.scrollHeight - el.clientHeight,
    ])
    if (process.env.NOCTLUME_TRANSFER_SCREEN)
      await page.screenshot({ path: process.env.NOCTLUME_TRANSFER_SCREEN + '-' + label + '.png' })
    assert.deepEqual(size, [0, 0], label + ' fully fits')
  }
  const open = async (q = '') => {
    await page.goto(origin + '/?' + q)
    const en = q.includes('en')
    if (!en) await button('Импорт плейлиста', page).waitFor()
    await button(en ? 'From other apps' : 'Из других приложений', page).click()
    await step('source')
  }
  const paste = async (text) => {
    await radio('Вставить текст').click()
    await dialog.locator('textarea').fill(text)
    await button('Проверить список').click()
    await step('review')
  }
  const choose = async (index) => {
    await rows.nth(index).click()
    await step('resolve')
  }
  const send = async (count) => {
    await step('consent')
    assert.equal(await dialog.locator('li').count(), count)
    await button('Отправить запросы').click()
  }

  await open()
  await page.evaluate(() => (window.holdWorker = true))
  await upload('pause.csv', 'Artist,Title\nField,Polar')
  await step('busy')
  assert.equal(await page.evaluate(() => window.liveImports), 1)
  await page.keyboard.press('Escape')
  await step('source')
  assert.equal(await page.evaluate(() => window.liveImports), 0)
  await page.keyboard.press('Escape')
  await dialog.waitFor({ state: 'hidden' })
  await page.evaluate(() => (window.holdImport = true))
  await button('Импорт плейлиста', page).click()
  await page.waitForFunction(() => window.resumeImport)
  await page.getByRole('radio', { name: 'Мои файлы', exact: true }).click()
  await page.getByRole('heading', { name: 'Мои файлы', exact: true }).waitFor()
  await page.evaluate(async () => {
    window.resumeImport()
    await new Promise((resolve) => setTimeout(resolve, 0))
  })
  assert.equal(await page.evaluate(() => window.writeCount), 0)
  console.log('PASS cancellation terminates import worker, detached native import cannot insert a stale list')

  await open()
  await assertFit('source')
  const service = dialog.getByLabel('Исходное приложение')
  await service.selectOption('youtube')
  await dialog.getByText(/Google Takeout/).waitFor()
  await upload('invalid.json', '{')
  await dialog.getByRole('alert').waitFor()
  await upload('large.csv', Buffer.alloc(8 * 1024 * 1024 + 1))
  await dialog.getByText(/Файл больше 8/).waitFor()
  await upload('Keep.csv', 'Artist,Title\nField,Polar\nField,Glass\nField,Polar\nWrong,Unknown')
  await step('review')
  assert.equal(await page.evaluate(() => window.liveImports), 0)
  await assertFit('review')
  assert.equal(await rows.count(), 4)
  assert.equal(await dialog.locator('[data-status="review"]').count(), 1)
  assert.equal(await button('Искать в Яндексе').count(), 0)
  await button('Список пропусков').click()
  await step('copy')
  const text = dialog.locator('textarea')
  assert.equal(await text.inputValue(), '2. Field Glass\n4. Wrong Unknown')
  assert.equal(await text.evaluate((field) => field.selectionEnd), (await text.inputValue()).length)
  await page.keyboard.press('Escape')
  await step('review')
  await choose(1)
  await assertFit('resolve')
  assert.equal(await rows.count(), 2)
  await rows.nth(1).press('Enter')
  await step('review')
  assert.equal(await rows.nth(1).evaluate((row) => row === document.activeElement), true)
  await choose(0)
  await button('Не добавлять').click()
  assert.equal(await dialog.locator('[data-status="skip"]').count(), 1)
  await choose(0)
  await button('Вернуть строку').click()
  await dialog.getByLabel('Показать строки').selectOption('missing')
  assert.equal(await rows.count(), 1)
  await choose(0)
  const input = dialog.getByLabel('Исполнитель или название')
  await input.fill('Cove')
  await input.press('Enter')
  await rows.first().click()
  await dialog.getByText('Нет таких строк').waitFor()
  await button('Создать плейлист').click()
  await page.waitForFunction(() => window.fixture.lists.length === 2)
  const [created, original] = await page.evaluate(() => window.fixture.lists)
  assert.deepEqual(
    created.tracks.map((track) => track.file),
    ['key-0', 'key-2', 'key-0', 'key-3'],
  )
  assert.notEqual(created.id, original.id)
  assert.equal(created.title, original.title)
  assert.equal(created.shared, false)
  assert.equal(original.shared, true)
  assert.equal(original.tracks.length, 1)
  assert.deepEqual(await ids(), [])
  assert.deepEqual(await page.evaluate(() => window.native), [])
  console.log(
    'PASS offline import, validation, review, manual match, exclusions, focus and new private playlist',
  )
  const sameFile = 'Artist,Title,Album\nField,Polar,Set 0\nField,Glass,Set 2\nField,Polar,Set 0\nField,Cove,Set 3'
  const submitAgain = async () => {
    await step('source')
    await upload('Keep.csv', sameFile)
    await step('review')
    assert.equal(await dialog.locator('[data-status="ready"]').count(), 4)
    await button('Создать плейлист').click()
    await step('duplicate')
  }
  await button('Из других приложений', page).click()
  await submitAgain()
  await assertFit('duplicate')
  assert.ok(await button('Оставить как есть').evaluate(el => el === document.activeElement))
  assert.equal(await page.evaluate(() => window.writeCount), 1)
  await button('Оставить как есть').press('Enter')
  await dialog.waitFor({ state: 'hidden' })
  assert.deepEqual(await page.evaluate(() => window.fixture.lists), [created, original])
  await page.evaluate(() => sessionStorage.setItem('mock-playlists', JSON.stringify(window.fixture.lists)))
  await open()
  // The host serializes JSON, omitting undefined fields such as missing cover art.
  const persisted = await page.evaluate(() => window.fixture.lists)
  assert.deepEqual(persisted, JSON.parse(JSON.stringify([created, original])))
  await submitAgain()
  assert.equal(await page.evaluate(() => window.writeCount), 0)
  await button('Назад').click()
  await step('review')
  assert.equal(await rows.count(), 4)
  await button('Создать плейлист').click()
  await step('duplicate')
  await page.evaluate(() => { window.rejectSave = true })
  await button('Создать копию').click()
  await dialog.getByRole('alert').waitFor()
  await step('duplicate')
  await page.evaluate(() => { window.rejectSave = false })
  await button('Создать копию').evaluate(el => { el.click(); el.click() })
  await dialog.waitFor({ state: 'hidden' })
  const copied = await page.evaluate(() => window.fixture.lists)
  assert.equal(copied.length, 3)
  assert.notEqual(copied[0].id, created.id)
  assert.deepEqual(copied[0].tracks, created.tracks)
  assert.deepEqual(copied.slice(1), persisted)
  assert.equal(await page.evaluate(() => window.writeCount), 2)

  await page.evaluate(() => {
    window.nativeData = { title: 'Keep', keys: ['key-0', 'key-2', 'key-0', 'key-3'], skipped: 0 }
  })
  await button('Импорт плейлиста', page).click()
  await button('Оставить как есть').waitFor()
  await assertFit('native-duplicate')
  // The standalone duplicate prompt has no playlistTransfer parent. Its
  // shadow canvas is sized on a later frame, after the controls are visible.
  await dialog.evaluate(async () => {
    await document.fonts.ready
    for (let frame = 0; frame < 4; frame++) await new Promise(requestAnimationFrame)
  })
  await assertFit('native-duplicate-painted')
  assert.equal(await page.evaluate(() => window.writeCount), 2)
  await button('Создать копию').click()
  await dialog.waitFor({ state: 'hidden' })
  assert.deepEqual(await page.evaluate(() => window.native), ['playlistImport'])
  assert.equal(await page.evaluate(() => window.writeCount), 3)
  assert.deepEqual(await page.evaluate(() => window.fixture.lists[0].tracks), created.tracks)
  await open('en&offline')
  await upload('Keep.csv', 'Artist,Title\nField,Cove')
  await step('review')
  await button('Create playlist').click()
  await step('duplicate')
  await assertFit('english-duplicate')
  assert.doesNotMatch(await dialog.innerText(), /[А-Яа-яЁё]/)
  await button('Keep existing').click()
  await dialog.waitFor({ state: 'hidden' })
  assert.equal(await page.evaluate(() => window.writeCount), 0)
  console.log('PASS duplicate import across reopen and reload, explicit copy, failed write, native picker and English')

  const transferAgain = async () => {
    await upload('Steps.csv', 'Artist,Title\nField,Polar\nField,Signal\nField,Cove\nField,Polar\nField,Signal')
    await step('review')
  }
  const restore = lists => page.evaluate(value => {
    sessionStorage.setItem('mock-playlists', JSON.stringify(value))
  }, lists)
  await open()
  await transferAgain()
  await dialog.getByLabel('Название нового плейлиста').fill('My list')
  await choose(4)
  await button('Не добавлять').click()
  await step('review')
  await button('Создать плейлист').click()
  await dialog.waitFor({ state: 'hidden' })
  const [partial, untouched] = await page.evaluate(() => window.fixture.lists)
  assert.deepEqual(partial.tracks.map(t => t.file), ['key-0', 'key-3', 'key-0'])
  assert.equal(partial.importProgress.slots, '+?++-')
  const current = { ...partial, title: 'Renamed', pinned: true, shared: true, folder: 'Shelf', cover: 'art' }
  await restore([untouched, current])
  await open('en&extra')
  await transferAgain()
  await assertFit('resume-preview')
  assert.equal(await dialog.getByLabel('Saved playlist').inputValue(), 'Renamed')
  assert.equal(await dialog.getByLabel('Show rows').inputValue(), 'pending')
  assert.equal(await rows.count(), 1)
  await rows.first().getByText('Signal').waitFor()
  assert.equal(await rows.first().locator('small').first().textContent(), '2')
  await dialog.getByLabel('Show rows').selectOption('all')
  assert.equal(await rows.count(), 5)
  assert.equal(await rows.evaluateAll(items => items.filter(item => item.disabled).length), 3)
  assert.equal(await dialog.locator('[data-status="skip"]').count(), 1)
  await button('Complete playlist').click()
  await step('duplicate')
  await assertFit('resume-confirm')
  assert.doesNotMatch(await dialog.innerText(), /[А-Яа-яЁё]/)
  await dialog.getByText(/Other profiles/).waitFor()
  assert.equal(await page.evaluate(() => window.writeCount), 0)
  await page.keyboard.press('Escape')
  await step('review')
  assert.equal(await dialog.getByLabel('Show rows').inputValue(), 'all')
  await button('Complete playlist').click()
  await button('Keep existing').click()
  await dialog.waitFor({ state: 'hidden' })
  assert.equal(await page.evaluate(() => window.writeCount), 0)
  await button('From other apps', page).click()
  await transferAgain()
  await button('Complete playlist').click()
  await page.evaluate(() => { window.rejectSave = true })
  await button('Add tracks').click()
  await dialog.getByRole('alert').waitFor()
  await step('duplicate')
  const priorLists = JSON.parse(JSON.stringify([untouched, current]))
  assert.deepEqual(await page.evaluate(() => window.fixture.lists), priorLists)
  await page.evaluate(() => { window.rejectSave = false })
  await button('Add tracks').evaluate(el => { el.click(); el.click() })
  await dialog.waitFor({ state: 'hidden' })
  assert.equal(await page.evaluate(() => window.writeCount), 2)
  const finalLists = await page.evaluate(() => window.fixture.lists)
  assert.equal(finalLists.length, 2)
  assert.deepEqual(finalLists[0], priorLists[0])
  const updated = finalLists[1]
  assert.deepEqual(updated, { ...priorLists[1], tracks: updated.tracks, importProgress: updated.importProgress })
  assert.deepEqual(updated.tracks.map(t => t.file), ['key-0', 'key-4', 'key-3', 'key-0'])
  assert.equal(updated.importProgress.slots, '++++-')
  await restore(finalLists)
  await open('extra')
  await transferAgain()
  await button('Выбрать действие').click()
  await dialog.getByText(/Все выбранные треки уже в плейлисте/).waitFor()
  await button('Оставить как есть').click()
  assert.equal(await page.evaluate(() => window.writeCount), 0)
  const changed = { ...current, tracks: [current.tracks[1], current.tracks[0], current.tracks[2]] }
  await restore([untouched, changed])
  await open('extra')
  await transferAgain()
  await dialog.getByText(/Состав плейлиста изменился/).waitFor()
  await button('Выбрать действие').click()
  await step('duplicate')
  assert.equal(await button('Добавить треки').count(), 0)
  await assertFit('resume-changed')
  await button('Создать копию').click()
  await dialog.waitFor({ state: 'hidden' })
  const copies = await page.evaluate(() => window.fixture.lists)
  assert.equal(copies.length, 3)
  assert.notEqual(copies[0].id, changed.id)
  assert.equal(copies[0].shared, false)
  assert.equal(copies[0].importProgress, undefined)
  assert.deepEqual(copies.slice(1), JSON.parse(JSON.stringify([untouched, changed])))
  console.log('PASS partial transfer after reload, stable ID and order, repeats, exclusions, cancel, retry and protected edits')

  const legacy = { ...untouched, title: 'Steps', tracks: partial.tracks.slice(0, 2) }
  await restore([legacy])
  await open('extra')
  await upload('Steps.csv', 'Artist,Title\nField,Polar\nField,Signal\nField,Cove')
  await step('review')
  await button('Создать плейлист').click()
  await step('duplicate')
  await dialog.getByText(/Нашли одноимённый плейлист/).waitFor()
  await assertFit('legacy-confirm')
  assert.equal(await page.evaluate(() => window.writeCount), 0)
  await button('Добавить треки').click()
  await dialog.waitFor({ state: 'hidden' })
  const restored = await page.evaluate(() => window.fixture.lists)
  assert.equal(restored.length, 1)
  assert.equal(restored[0].id, legacy.id)
  assert.deepEqual(restored[0].tracks.map(t => t.file), ['key-0', 'key-4', 'key-3'])
  console.log('PASS legacy partial import adds the missing middle track only on explicit approval')

  const editions = 'Artist,Title,Explicit,Live,Clean\nField,Edition,true,true,\nField,Edition,false,false,\nField,Polar,true,,true'
  await open('en&editions')
  await upload('Versions.csv', editions)
  await step('review')
  await rows.nth(0).getByText(/Live · Explicit/).first().waitFor()
  await rows.nth(1).getByText(/Studio · Clean/).first().waitFor()
  await rows.nth(2).getByText(/Conflicting edition labels/).waitFor()
  assert.equal(await dialog.locator('[data-status="review"]').count(), 1)
  await button('Create playlist').click()
  await dialog.waitFor({ state: 'hidden' })
  const versions = await page.evaluate(() => window.fixture.lists)
  assert.deepEqual(versions[0].tracks.map(t => [t.explicit, t.live]), [[true, true], [false, false]])
  await restore(versions)
  await open('editions')
  await upload('Versions.csv', editions)
  await step('review')
  assert.equal(await rows.count(), 1)
  await rows.first().getByText(/Противоречивые пометки/).waitFor()
  await choose(0)
  await rows.first().click()
  await step('review')
  await button('Дополнить плейлист').click()
  await button('Добавить треки').click()
  await dialog.waitFor({ state: 'hidden' })
  const finished = await page.evaluate(() => window.fixture.lists)
  assert.equal(finished[0].id, versions[0].id)
  assert.deepEqual(finished[0].tracks.map(t => t.file), ['edition-0', 'edition-1', 'key-0'])
  console.log('PASS explicit/live and clean/studio survive worker transfer, conflicting labels need manual review after reload')

  await open('en&offline')
  await assertFit('english')
  await upload(
    'several.json',
    JSON.stringify({
      playlists: [
        { name: 'Empty', items: [] },
        { name: 'Archive', items: [{ track: { name: 'Polar', artists: [{ name: 'Field' }] } }] },
      ],
    }),
  )
  await step('review')
  assert.ok(await button('Create playlist').isDisabled())
  await dialog.getByLabel('Playlist in file').selectOption('1')
  await step('review')
  await assertFit('english-review')
  assert.equal(await dialog.getByLabel('New playlist name').inputValue(), 'Archive')
  assert.ok(await button('Create playlist').isEnabled())
  await button('Change list').click()
  await upload('Takeout.csv', 'Video ID,Time Added\nabcd12345xy,2026-01-02')
  await step('review')
  await rows.first().getByText('Link or ID only').waitFor()
  assert.equal(await button('Search Yandex').count(), 0)
  await choose(0)
  await dialog.getByText(/No title was included/).waitFor()
  assert.equal(await dialog.getByText(/abcd12345xy/).count(), 0)
  await assertFit('english-resolve')
  assert.deepEqual(await ids(), [])
  console.log('PASS multi-playlist file, ID-only guidance, offline account, English and narrow layout')

  await open()
  await radio('Вставить текст').click()
  await assertFit('paste')
  await paste('Field — Polar\n'.repeat(65))
  assert.equal(await rows.count(), 32)
  await button('Следующие строки').click()
  await button('Следующие строки').click()
  assert.equal(await rows.count(), 1)
  await button('Предыдущие строки').click()
  assert.equal(await rows.count(), 32)
  await page.keyboard.press('Escape')
  await dialog.waitFor({ state: 'hidden' })
  assert.equal(await page.evaluate(() => window.fixture.lists.length), 1)
  console.log('PASS pasted input, paginated rows and dismiss without writing')
  await page.goto(origin + '/?online')
  await page.getByRole('radio', { name: 'Медиатека', exact: true }).click()
  await page.getByRole('heading', { name: /^Мои плейлисты\s*1$/ }).waitFor()
  await button('Из других приложений', page).click()
  await step('source')
  await paste(
    [
      'Sky — Visible',
      'North — Saved',
      'Field — Glass',
      'Sky — Retry',
      'Sky — Visible',
      'https://youtu.be/abcd12345xy',
      'C:\\private\\path.mp3',
    ].join('\n'),
  )
  await assertFit('online')
  assert.equal(await dialog.locator('[data-status="ready"]').count(), 1)
  await button('Искать в Яндексе').click()
  await step('consent')
  await assertFit('consent')
  assert.deepEqual(await dialog.locator('li').allTextContents(), ['Sky Visible', 'Sky Retry'])
  assert.deepEqual(await ids(), [])
  await button('Назад').click()
  assert.deepEqual(await ids(), [])
  await button('Искать в Яндексе').click()
  await send(2)
  await step('review')
  await assertFit('failure')
  assert.equal(await dialog.locator('[data-status="ready"]').count(), 3)
  await dialog.getByText('Ошибка поиска').waitFor()
  assert.deepEqual(await ids(), [
    ['Sky Visible', 0],
    ['Sky Retry', 0],
  ])
  const interval = await page.evaluate(() => window.queries[1].time - window.queries[0].time)
  assert.ok(interval >= 995, 'No more than one query per second')
  await page.evaluate(() => {
    window.recovered = true
  })
  await button('Повторить пропуски').click()
  assert.deepEqual(await dialog.locator('li').allTextContents(), ['Sky Retry'])
  await send(1)
  await step('review')
  assert.equal(await dialog.locator('[data-status="ready"]').count(), 4)
  assert.equal(await button('Искать в Яндексе').count(), 0)
  await choose(5)
  await assertFit('online-resolve')
  for (const unsafe of [
    'https://example.com/song',
    'C:\\private\\file.mp3',
    'spotify:track:fake',
    'abcd12345xy',
  ]) {
    await input.fill(unsafe)
    assert.ok(await button('Искать в Яндексе').isDisabled())
  }
  await input.fill('Sky Edition')
  await button('Искать в Яндексе').click()
  assert.equal((await ids()).length, 3)
  await send(1)
  await step('resolve')
  assert.equal(await rows.count(), 2)
  await rows.first().getByText(/Live/).waitFor()
  await rows
    .last()
    .getByText(/Acoustic/)
    .waitFor()
  await rows.last().click()
  await step('review')
  await rows
    .last()
    .getByText(/Acoustic/)
    .waitFor()
  await button('Создать плейлист').click()
  await page.waitForFunction(() => window.fixture.lists.length === 2)
  assert.deepEqual(await page.evaluate(() => window.fixture.lists[0].tracks.map((t) => t.id)), [
    'remote-Visible',
    'liked',
    'remote-Retry',
    'remote-Visible',
    'acoustic',
  ])
  assert.deepEqual(await ids(), [
    ['Sky Visible', 0],
    ['Sky Retry', 0],
    ['Sky Retry', 0],
    ['Sky Edition', 0],
  ])
  console.log(
    'PASS library shortcut, online consent, bounded rate, missing only, manual title, safe queries and versions',
  )

  await open('online')
  await paste('Sky — Visible\nSky — Delay\nSky — Next')
  await button('Искать в Яндексе').click()
  await send(3)
  await page.waitForFunction(() => !!window.finish)
  await button('Отмена').click()
  await step('review')
  assert.equal(await dialog.locator('[data-status="ready"]').count(), 1)
  await page.evaluate(() => window.finish())
  await page.waitForTimeout(1100)
  assert.equal(await dialog.locator('[data-status="ready"]').count(), 1)
  assert.deepEqual(await ids(), [
    ['Sky Visible', 0],
    ['Sky Delay', 0],
  ])
  await button('Другой список').click()
  await paste(Array.from({ length: 25 }, (_, i) => 'Sky — Piece ' + i).join('\n'))
  await button('Искать в Яндексе').click()
  await step('consent')
  assert.equal(await dialog.locator('li').count(), 20)
  await assertFit('limit')
  await page.keyboard.press('Escape')
  await step('review')
  assert.deepEqual(await ids(), [
    ['Sky Visible', 0],
    ['Sky Delay', 0],
  ])
  assert.equal(await page.evaluate(() => window.fixture.lists.length), 1)
  console.log('PASS cooperative cancel preserves completed queries, discards late results and limits batches')
  await open('online')
  await radio('Ссылка').click()
  const url = dialog.getByLabel('Публичная ссылка на плейлист Яндекс Музыки')
  await url.fill(link.replace('12345', 'sample.login'))
  await button('Файл · Яндекс Музыка').waitFor()
  assert.equal(await button('Запросить плейлист').count(), 0)
  await url.fill('https://music.youtube.com/playlist?list=PL_test_123&from=example')
  await button('Файл · YouTube Music').click()
  assert.equal(await dialog.getByLabel('Исходное приложение').inputValue(), 'youtube')
  await dialog.getByText(/Google Takeout/).waitFor()
  await radio('Ссылка').click()
  assert.equal(await url.inputValue(), '')
  await url.fill('https://example.invalid/users/12345/playlists/300')
  assert.ok(await button('Запросить плейлист').isDisabled())
  assert.deepEqual(await ids(), [])
  assert.deepEqual(await page.evaluate(() => window.playlists), [])
  console.log('PASS profile-name and YouTube Music links show local export help, unknown hosts stay disabled')
  await url.fill(link)
  await assertFit('link')
  assert.deepEqual(await page.evaluate(() => window.playlists), [])
  await page.evaluate(() => {
    window.deny = true
  })
  await button('Запросить плейлист').click()
  await dialog.getByRole('alert').waitFor()
  await page.evaluate(() => {
    window.deny = false
  })
  await radio('Вставить текст').click()
  await dialog.locator('textarea').fill(link + '?foo=secret')
  await button('Проверить ссылку').click()
  assert.equal(await url.inputValue(), link)
  await button('Запросить плейлист').click()
  await step('review')
  assert.equal(await rows.count(), 3)
  assert.equal(await dialog.locator('[data-status="ready"]').count(), 2)
  assert.deepEqual(await page.evaluate(() => window.playlists), [
    ['300', '12345'],
    ['300', '12345'],
  ])
  assert.deepEqual(await ids(), [])
  await page.evaluate(() => {
    window.rejectSave = true
  })
  await button('Создать плейлист').click()
  await dialog.getByRole('alert').waitFor()
  assert.equal(await rows.count(), 3)
  assert.equal(await page.evaluate(() => window.fixture.lists.length), 1)
  await page.evaluate(() => {
    window.rejectSave = false
    window.delaySave = true
  })
  await button('Создать плейлист').evaluate((btn) => {
    btn.click()
    btn.click()
  })
  await page.waitForFunction(() => !!window.resumeSave)
  await page.keyboard.press('Escape')
  await step('busy')
  await page.evaluate(() => window.resumeSave())
  await dialog.waitFor({ state: 'hidden' })
  assert.deepEqual(await page.evaluate(() => window.fixture.lists[0].tracks.map((t) => t.id)), ['713', '713'])
  assert.equal(await page.evaluate(() => window.writeCount), 2)
  assert.equal(await page.evaluate(() => window.fixture.lists.length), 2)
  console.log(
    'PASS public playlist metadata, consent, denial, async write failure and duplicate submit prevention',
  )

  await button('Экспорт плейлиста', page).click()
  const format = dialog.getByRole('combobox', { name: 'Формат', exact: true })
  await format.selectOption('playlist-json')
  await dialog.getByText(/Готово к экспорту/).waitFor()
  await assertFit('export')
  const download = button('Сохранить как…')
  await page.evaluate(() => {
    window.cancelSave = true
  })
  await download.click()
  await page.waitForFunction(() => window.documents.length === 1)
  await page.evaluate(() => {
    window.cancelSave = false
  })
  await download.click()
  await dialog.waitFor({ state: 'hidden' })
  await button('Экспорт плейлиста', page).click()
  await format.selectOption('playlist-csv')
  await dialog.getByText(/Готово к экспорту/).waitFor()
  await download.click()
  await dialog.waitFor({ state: 'hidden' })
  const saved = await page.evaluate(() => window.documents)
  assert.deepEqual(
    saved.map((doc) => doc.kind),
    ['playlist-json', 'playlist-json', 'playlist-csv'],
  )
  for (const doc of saved) {
    const list = parsePlaylist(doc.text, doc.kind === 'playlist-json' ? 'list.json' : 'list.csv')
    assert.deepEqual(
      list.rows.map((row) => row.title),
      ['Cloud (Studio)', 'Cloud (Studio)'],
    )
    assert.doesNotMatch(doc.text, /713|https|key-3/)
  }
  await button('Экспорт плейлиста', page).click()
  await dialog.getByRole('combobox', { name: 'Плейлист', exact: true }).selectOption('kept')
  await format.selectOption('xspf')
  await download.click()
  await page.waitForFunction(() => window.native.length > 0)
  assert.deepEqual(await page.evaluate(() => window.native), ['playlistExport'])
  assert.equal(await page.evaluate(() => window.liveImports), 0)
  console.log('PASS portable export report, cancel, CSV, JSON, round-trip duplicates and native XSPF dispatch')
  assert.deepEqual(errors, [])
} finally {
  await browser.close()
}
