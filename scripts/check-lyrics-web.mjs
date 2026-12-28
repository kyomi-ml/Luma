// Production Vite build, isolated synthetic profile, silent WAV and mock host only.
import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, root, serve } from './web-audio-fixture.mjs'
import { silence } from '../cloud/test-helpers.mjs'
import { byteRange } from '../cloud/input.mjs'

function bridge() {
  const params = new URLSearchParams(location.search)
  const enrich = params.has('metadata')
  const named = params.has('named')
  const account = enrich ? { name: 'Test', uid: '123' } : null
  const known = {
    id: '804', title: 'Fixture', artist: 'Test', seconds: 33, album: 'Sample',
    cover: 'https://avatars.yandex.net/get-music-content/42/sample/400x400',
  }
  const id = params.has('alt') ? 'local-b' : 'local-a'
  const local = !params.has('catalog')
  const track = {
    id: '712',
    title: 'Fixture',
    artist: 'Test',
    seconds: 33,
    description: '00:00 Opening\n00:04 Part two\n00:21 Ending',
  }
  if (local) Object.assign(track, { file: id, lyrics: '[00:00]Embedded\n[00:09]Second' })
  if (enrich) {
    Object.assign(track, { id: 'local-sample', titleFromFile: false, digest: 'c'.repeat(64) })
    if (named) Object.assign(track, { titleFromFile: true, artist: 'Локальный файл', title: 'Test — Fixture' })
    if (!params.has('embedded')) delete track.lyrics
  }
  const profile = enrich ? 'metadata' : params.has('other') ? 'other' : 'primary'
  const state = (window.fixture = {
    volume: 0,
    queue: [track],
    files: local ? [track] : [],
    position: 0,
    settings: {
      language: params.has('en') ? 'en' : 'ru',
      motion: false,
      autoplay: false,
      sounds: false,
      privateMode: params.has('private'),
      autoFileMetadata: !params.has('disabled'),
      updates: false,
      originals: false,
      lastSoundOutput: 'test',
      rate: 1.25,
    },
    ...JSON.parse(sessionStorage.getItem(profile) || '{}'),
  })
  window.captions = []
  window.exports = []
  window.providerRequests = 0
  window.queries = []
  window.lyricIds = []
  const play = HTMLMediaElement.prototype.play
  HTMLMediaElement.prototype.play = function () {
    window.media = this
    this.muted = true
    return play.call(this)
  }
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: {
      listen(name, callback) {
        if (name === 'caption') window.publishCaption = callback
      },
    },
    core: {
      async invoke(method, { name, args }) {
        switch (name) {
          case 'init':
            return location.origin + '/'
          case 'profileOpen':
            return { epoch: 1, name: profile, unowned: [], groups: {}, shared: [], people: [], account }
          case 'account':
            return account
          case 'playlists':
            return { items: [] }
          case 'favorites':
            return []
          case 'search':
            window.queries.push(args[0])
            return { tracks: [known] }
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite':
            Object.assign(state, structuredClone(args[0].value))
            sessionStorage.setItem(
              profile,
              JSON.stringify({ lyricEdits: state.lyricEdits, trackNotes: state.trackNotes, fileMatches: state.fileMatches }),
            )
            return
          case 'chart':
            return named ? [known] : []
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'cloud':
            if (args[0].request.op === 'owned') return ['local-a']
            return { connected: false, local: [], cached: [] }
          case 'device':
            return { id: 'test', name: 'Silent' }
          case 'stream':
            return { url: location.origin + '/fixture.wav', tag: 'Wave' }
          case 'lyrics':
            window.lyricIds.push(args[0])
            window.providerRequests++
            return '[00:00]Provider sample'
          case 'caption':
            window.captions.push(args[0])
            return
          case 'saveDocument':
            window.exports.push(args[0])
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
  args: ['--disable-background-networking', '--mute-audio'],
})
try {
  const page = await browser.newPage({
    viewport: { width: 1366, height: 800 },
    reducedMotion: 'reduce',
    serviceWorkers: 'block',
  })
  page.setDefaultTimeout(5800)
  const errors = []
  page.on('pageerror', (e) => {
    errors.push(e.message)
    console.error(e.message)
  })
  await page.route('**/*', serve)
  await page.route('https://avatars.yandex.net/get-music-content/42/sample/*', (route) =>
    route.fulfill({ path: root + '/icon.png', headers: { 'access-control-allow-origin': origin } }))
  const silent = silence(33 * 88200 + 44)
  await page.route(origin + '/files/local-*', (route) => {
    const range = route.request().headers().range
    const { start, end } = byteRange(range, silent.length)
    const headers = { 'accept-ranges': 'bytes' }
    if (range) headers['content-range'] = 'bytes ' + start + '-' + end + '/' + silent.length
    return route.fulfill({
      status: range ? 206 : 200,
      headers,
      contentType: 'audio/wav',
      body: silent.subarray(start, end + 1),
    })
  })
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.addInitScript(bridge)
  const action = (name) => page.locator('footer [data-player-tool="' + name + '"]')
  const sheet = page.locator('.inspectorScroll .lyricView').first()
  const panel = page.locator('.inspectorScroll')
  const modal = page.locator('dialog[open]').last()
  const button = (name, root = modal) => root.getByRole('button', { name, exact: true })
  const radio = (name) => modal.getByRole('radio', { name, exact: true })
  const seek = page.locator('.ltTransport input[type=range]')
  const close = async () => {
    await page.keyboard.press('Escape')
    await modal.waitFor({ state: 'hidden' })
  }
  const open = async (q = '') => {
    await page.setViewportSize({ width: 1366, height: 800 })
    await page.goto(origin + '/?' + q)
    const play = page.locator('footer .mainPlay')
    await play.click()
    await page.waitForFunction(() => window.media?.currentTime > 0.1)
    await play.click()
    await page.waitForFunction(() => window.media?.paused)
    await action('lyrics').click()
    await sheet.waitFor()
  }
  const tools = () => button('Текст и заметки', sheet).click()
  const fit = async (label) => {
    const geometry = await modal.evaluate((d) => {
      const area = d.querySelector('.ltPage')
      return [
        d.scrollWidth - d.clientWidth,
        d.scrollHeight - d.clientHeight,
        area.scrollWidth - area.clientWidth,
      ]
    })
    if (process.env.NOCTLUME_LYRIC_SCREEN)
      await page.screenshot({ path: process.env.NOCTLUME_LYRIC_SCREEN + '-' + label + '.png' })
    assert.deepEqual(geometry, [0, 0, 0], label + ' fits')
  }

  await open()
  await sheet.getByText('Embedded', { exact: true }).waitFor()
  await tools()
  await page.setViewportSize({ width: 870, height: 600 })
  await fit('embedded')
  const input = modal.locator('input[type=file]')
  const load = (text) =>
    input.setInputFiles({ name: 'sample.lrc', mimeType: 'text/plain', buffer: Buffer.from(text) })
  await load(' ')
  await modal.getByRole('alert').waitFor()
  await load(Buffer.alloc(1024 * 1024 + 1))
  await modal.getByText(/Слишком большой/).waitFor()
  const content = '[Verse 1]\n[00:01][00:14]<00:01>Word <00:02.50>two<00:03.50>\n[Chorus]\n[00:26]Last'
  await load(content)
  await fit('import')
  await button('Выбрать этот текст').click()
  await button('Позже на 0,25 с').click()
  await modal.getByText('+250 мс').waitFor()
  await fit('timing')
  await button('Сохранить LRC').click()
  await modal.getByLabel('Формат файла').selectOption('ordinary')
  await button('Сохранить LRC').click()
  const [enhanced, regular] = await page.evaluate(() => window.exports)
  assert.equal(enhanced.kind, 'lyrics')
  assert.match(enhanced.text, /\[00:01\.250\]<00:01\.250>Word <00:02\.750>two/)
  assert.match(regular.text, /\[00:14\.250\]Word two/)
  assert(!regular.text.includes('<'))
  await load('[00:01]Do not replace')
  await button('Сохранить копию').click()
  await button('Отмена').click()
  assert.equal(await page.evaluate(() => window.exports.at(-1).text), content)
  await seek.fill('1.5')
  await close()
  await sheet.locator('.lyricWord').filter({ hasText: 'Word' }).waitFor()
  const parts = sheet.getByLabel('Часть песни')
  await parts.selectOption('1')
  await page.waitForFunction(() => Math.abs(window.media.currentTime - 26.25) < 0.01)
  await sheet.locator('.lyrics button.current').filter({ hasText: 'Last' }).waitFor()
  await page.locator('footer .waveSeek input').fill('13')
  await sheet.getByRole('timer').waitFor()
  await page.locator('footer .waveSeek input').fill('3')
  await sheet.locator('.lyricWord').filter({ hasText: 'two' }).waitFor()
  assert.equal(await page.evaluate(() => window.providerRequests), 0)
  console.log('PASS imported, embedded, Enhanced LRC, shift, sections, countdown, file copy and export')

  await button('Текст поверх окон', panel).click()
  await page.waitForFunction(() => window.captions.at(-1) === 'noctlume')
  await tools()
  await modal.getByRole('switch').check()
  await page.waitForFunction(() => window.captions.at(-1)?.startsWith('~ncl1~'))
  const caption = await page.evaluate(() => window.captions.at(-1))
  await modal.getByLabel('Источник текста').selectOption('embedded')
  await modal.getByText('0 мс', { exact: true }).waitFor()
  await modal.getByLabel('Источник текста').selectOption('imported')
  await modal.getByText('+250 мс').waitFor()
  await radio('Метки').click()
  await fit('markers')
  await button('Править главы').click()
  await fit('chapter')
  const chapters = modal.getByLabel('Таймкоды и названия глав')
  await chapters.fill('00:05 First\n00:05 Second')
  assert.ok(await button('Сохранить главы').isDisabled())
  await chapters.fill('00:05 First\n00:18 Second')
  await button('Сохранить главы').click()
  await modal.getByText('Second', { exact: true }).click()
  await page.waitForFunction(() => Math.abs(window.media.currentTime - 18) < 0.01)
  await modal.getByLabel('Комментарий к отметке').fill('My private marker')
  await button('Отметить момент').click()
  await modal.getByText('My private marker', { exact: true }).waitFor()
  await button('Удалить отметку').click()
  await button('Вернуть отметку').click()
  await seek.fill('9')
  await modal.getByText('My private marker', { exact: true }).click()
  await page.waitForFunction(() => Math.abs(window.media.currentTime - 18) < 0.01)
  assert(!(await page.evaluate(() => window.captions.join(''))).includes('private marker'))
  await close()
  await page.setViewportSize({ width: 1366, height: 800 })
  await action('info').click()
  await panel.getByLabel('Перейти к отметке').selectOption('0')
  await page.waitForFunction(() => Math.abs(window.media.currentTime - 5) < 0.01)
  console.log(
    'PASS personal overlay opt-in, per-source shift, chapters, marker recovery, card seek and privacy',
  )

  await open('private&alt')
  await button('Текст поверх окон', panel).click()
  await page.waitForFunction(() => window.captions.length > 0)
  assert.equal(await page.evaluate(() => window.captions.at(-1)), 'noctlume')
  await open()
  await sheet.getByText('Last').waitFor()
  await tools()
  await page.setViewportSize({ width: 870, height: 600 })
  await radio('Разметка').click()
  await fit('editor')
  const field = modal.getByLabel('Личный текст')
  // Closing the player or switching profiles immediately after typing sends
  // checkpoint and flushes the writer in the same turn, before autosave runs.
  const checkpoint = await field.evaluate(async (area) => {
    const value = '[00:00]Last keystroke'
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(area, value)
    area.dispatchEvent(new Event('input', { bubbles: true }))
    window.dispatchEvent(new Event('checkpoint'))
    await new Promise((resolve) => setTimeout(resolve, 0))
    return Object.values(window.fixture.lyricEdits)[0].draft?.text
  })
  assert.equal(checkpoint, '[00:00]Last keystroke')
  await field.fill('First second\nNext')
  await modal.getByLabel('Что размечаем').selectOption('word')
  await seek.fill('2')
  await field.press('Control+Enter')
  await seek.fill('4')
  await button('Поставить время').click()
  await seek.fill('8')
  await button('Поставить время').click()
  await button('Отменить правку').click()
  assert.equal((await field.inputValue()).split('\n')[1], 'Next')
  await button('Повторить правку').click()
  assert.match(await field.inputValue(), /\[00:02\.000\]<00:02\.000>First <00:04\.000>second/)
  await button('Замедлить до 0,75×').click()
  await page.waitForFunction(() => window.media.playbackRate === 0.75)
  await button('Проверить').click()
  await fit('preview')
  await modal.locator('.lyrics button.current').filter({ hasText: 'Next' }).waitFor()
  await button('Продолжить правку').click()
  await button('Подогнать по длительности').click()
  await modal.getByLabel('Длительность исходной версии, с').fill('66')
  await fit('fit')
  await button('Пересчитать').click()
  assert.match(await field.inputValue(), /\[00:01\.000\]<00:01\.000>First <00:02\.000>second/)
  await field.fill('[00:12]Later\n[00:02]Earlier')
  assert.ok(await button('Применить').isDisabled())
  await button('По времени').click()
  assert.ok((await field.inputValue()).startsWith('[00:02.000]Earlier'))
  await field.fill('[01:12]Outside')
  await fit('invalid')
  assert.ok(await button('Применить').isDisabled())
  await button('Сохранить черновик').click()
  await close()
  await page.waitForFunction(() => window.media.playbackRate === 1.25)
  await page.waitForFunction(() => Object.values(window.fixture.lyricEdits)[0].draft?.text === '[01:12]Outside')
  console.log(
    'PASS line/word editor, actual media time, preview rate cleanup, validation, undo, redo, fit and draft',
  )

  await open()
  await tools()
  await radio('Разметка').click()
  assert.equal(await field.inputValue(), '[01:12]Outside')
  await field.fill('[00:00]Only mine')
  await button('Применить').click()
  await close()
  await sheet.getByText('Only mine', { exact: true }).waitFor()
  await open('private')
  await sheet.getByText('Only mine', { exact: true }).waitFor()
  await tools()
  await modal.getByText(/В приватном режиме/).waitFor()
  assert.equal(await modal.getByRole('switch').count(), 0)
  await open('alt')
  await sheet.getByText('Embedded', { exact: true }).waitFor()
  await tools()
  await radio('Метки').click()
  assert.equal(await modal.getByText('My private marker').count(), 0)
  await open('other')
  await sheet.getByText('Embedded', { exact: true }).waitFor()
  await open('catalog&en')
  await sheet.getByText('Provider sample', { exact: true }).waitFor()
  await button('Lyrics and notes', sheet).click()
  await page.setViewportSize({ width: 870, height: 600 })
  await fit('english')
  assert.equal(await button('Save LRC').count(), 0)
  assert.equal(await page.evaluate(() => window.providerRequests), 1)
  await button('Remove cached lyrics').click()
  await modal.getByText(/Copy removed/).waitFor()
  assert.equal(await page.evaluate(() => window.providerRequests), 1)
  await button('Refresh lyrics').click()
  await modal.getByText('Provider sample', { exact: true }).waitFor()
  await radio('Timing').click()
  assert.equal(await modal.getByLabel('Personal lyrics').inputValue(), '')
  assert.equal(await page.evaluate(() => window.providerRequests), 2)
  await fit('english-editor')
  console.log(
    'PASS persisted draft, recording and profile isolation, private mode, English, no service copying',
  )

  await open('metadata')
  await sheet.getByText('Provider sample', { exact: true }).waitFor()
  await page.waitForFunction(() => document.querySelector('footer .currentTrack .cover img')?.naturalWidth > 0)
  await page.waitForFunction(() => window.fixture.fileMatches?.entries?.['local-a']?.match?.album === 'Sample')
  assert.deepEqual(await page.evaluate(() => window.queries), ['Test Fixture'])
  assert.deepEqual(await page.evaluate(() => window.lyricIds), ['804'])
  const saved = await page.evaluate(() => window.fixture)
  assert.equal(saved.files[0].id, 'local-sample')
  assert.equal(saved.files[0].cover, undefined)
  assert.equal(saved.fileMatches.entries['local-a'].match.cover, 'https://avatars.yandex.net/get-music-content/42/sample/400x400')
  assert(!JSON.stringify(saved.fileMatches).includes('Provider sample'))
  await open('metadata&embedded')
  await sheet.getByText('Embedded', { exact: true }).waitFor()
  assert.deepEqual(await page.evaluate(() => window.lyricIds), [])
  for (const q of ['metadata&private', 'metadata&disabled']) {
    await open(q)
    await sheet.getByText('В файле нет текста', { exact: true }).waitFor()
    assert.deepEqual(await page.evaluate(() => window.lyricIds), [])
    assert.deepEqual(await page.evaluate(() => window.queries), [])
  }
  await open('metadata&named')
  await sheet.getByText('Provider sample', { exact: true }).waitFor()
  assert.deepEqual(await page.evaluate(() => window.queries), [])
  assert.deepEqual(await page.evaluate(() => window.lyricIds), ['804'])
  assert.equal(await page.evaluate(() => window.fixture.files[0].title), 'Test — Fixture')
  console.log('PASS local file metadata, on-demand lyrics, embedded priority, private mode and opt-out')
  await page.goto(origin + '/lyrics.html')
  await page.evaluate((payload) => window.publishCaption({ payload }), caption)
  assert.equal(await page.locator('mark').textContent(), 'two')
  await page.evaluate(() => window.publishCaption({ payload: '<b>Plain</b>' }))
  assert.equal(await page.locator('div').textContent(), '<b>Plain</b>')
  assert.equal(await page.locator('b').count(), 0)
  await page.evaluate(() =>
    window.publishCaption({ payload: '~ncl1~' + JSON.stringify(['Label', 0, 0, true]) }),
  )
  assert.equal(await page.getByRole('button', { name: 'Close' }).count(), 1)
  assert.deepEqual(errors, [])
  console.log('PASS floating caption page, word emphasis, plain text fallback and locale')
} finally {
  await browser.close()
}
