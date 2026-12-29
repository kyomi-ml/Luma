// Isolated synthetic Tauri, audio, journal and Discord. The only listening
// socket is the OBS source under test on 127.0.0.1, closed after the test.
import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { resolve } from 'node:path'
import { chromium } from 'playwright-core'
import { obsSource } from '../desktop/obs.mjs'
import { origin, serve } from './web-audio-fixture.mjs'

function install() {
  const secondProfile = !!sessionStorage.switched
  const song = (id) => ({
    id: String(id),
    artist: 'Fixture artist',
    title: 'Row ' + id,
    seconds: 33,
    cover: id === 2 ? 'nm://app/files/art-' + 'a'.repeat(64) : 'https://avatars.yandex.net/get-music-content/100/a.1/400x400',
  })
  const journal = Array.from({ length: 13 }, (_, i) => ({
    ...song(100 + i),
    eventId: 'launch-' + i,
    at: Date.now() - 400000 - i * 60000,
    seconds: 144,
  }))
  journal[2].titleFromFile = true
  journal[3].title = 'C:\\secret.mp3'
  journal[4].private = true
  const events = journal.map((row, i) => ({ id: row.eventId, at: row.at, ms: i === 0 ? 100 : 80000 }))
  const state = {
    settings: {
      language: location.search === '?en' ? 'en' : 'ru',
      sounds: false,
      motion: false,
      solid: true,
      updates: false,
      autoplay: false,
      eco: true,
    },
    queue: secondProfile ? [song(4)] : [song(1), song(2), song(3)],
    position: 0,
    volume: 0,
    journal: secondProfile ? [] : journal,
  }
  const f = (window.fixture = { state, events, saves: [], presence: [], updates: [], started: 0, stopped: 0,
    widgets: [], media: [], requests: [] })
  const play = HTMLMediaElement.prototype.play
  HTMLMediaElement.prototype.play = function () {
    this.muted = true
    return play.call(this)
  }
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: {
      listen(name, fn) {
        f.emit = (event, data) => fn({ payload: { event, data } })
      },
    },
    core: {
      async invoke(method, { name, args }) {
        switch (name) {
          case 'init':
            return location.origin + '/'
          case 'profileOpen':
            return {
              epoch: secondProfile ? 3 : 2,
              owner: secondProfile ? 4 : 3,
              name: 'Fixture',
              unowned: [],
              groups: {},
              shared: [],
              people: [],
            }
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite':
            Object.assign(state, structuredClone(args[0].value))
            return
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'chart':
            return [song(1)]
          case 'remoteStatus':
            return { addresses: [] }
          case 'device':
            return { id: 'silent', name: 'Synthetic' }
          case 'stream':
            return { url: location.origin + '/fixture.wav?stream=' + args[0], tag: 'Synthetic' }
          case 'lyrics':
            f.requests.push(args[0])
            return String(args[0]) === '1' ? '[00:00.00]Test 01?\n[00:04.00]Test 02\n[00:08.00]Test 03\n[00:12.00]Test 04' : 'No timing'
          case 'mediaSync':
            f.media.push(args[0])
            return { smtc: true, active: false }
          case 'widgetNow':
            if (!secondProfile && sessionStorage.switched && !args[0]) sessionStorage.widgetDetached = 'yes'
            f.widgets.push(args[0])
            return args[0] ? { folder: 'C:\\Synthetic\\Luma' } : null
          case 'presence':
            if (!secondProfile && sessionStorage.switched)
              sessionStorage.outgoing = args[0] ? 'active' : 'detached'
            f.presence.push(args)
            return
          case 'obsStart':
            f.started++
            if (f.hold)
              await new Promise((resolve) => {
                f.release = resolve
              })
            return {
              url: location.origin + '/fixture-source/',
              json: location.origin + '/fixture-source/now.json',
            }
          case 'obsUpdate':
            f.updates.push(args[2])
            return true
          case 'obsStop':
            if (!secondProfile && sessionStorage.switched && !args.length) sessionStorage.obsDetached = 'yes'
            f.stopped++
            return true
          case 'exitAfterSave':
            f.exited = true
            return
          case 'listenSummary':
            if (args[0].events) {
              f.queried = args[0]
              return { events: f.events }
            }
            return { ms: 0 }
          case 'saveDocument':
            f.saves.push(args[0])
            if (f.fail) throw Error('fixture')
            return !f.cancel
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
const source = obsSource()
try {
  const page = await browser.newPage({ viewport: { width: 1080, height: 770 }, serviceWorkers: 'block' })
  page.setDefaultTimeout(7500)
  const errors = []
  page.on('pageerror', (e) => {
    errors.push(e.message)
    console.error(e.message)
  })
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (s) => s.close())
  await page.addInitScript(install)
  const run = (fn) => page.evaluate(fn)
  const until = (fn) => page.waitForFunction(fn)
  const panel = page.locator('.prefBody')
  const nav = page.locator('.prefsNav nav')
  const action = (name) => panel.getByRole('button', { name, exact: true })
  const toggle = (name) => panel.getByRole('switch', { name, exact: true })
  const summary = (text) => panel.locator('summary').filter({ hasText: text })
  const shot = async (label) => {
    if (process.env.NOCTLUME_TEST_SHOTS === '1')
      await page.screenshot({
        path: resolve(import.meta.dirname, '../.cache/queue-test/media-' + label + '.png'),
      })
  }
  const both = () => nav.getByText('Интеграции', { exact: true }).click()
  await page.goto(origin)
  await page.locator('aside .bottom [aria-label="Настройки"]').click()
  await both()
  assert.equal(await run(() => fixture.started), 0)
  assert.equal(await run(() => !!fixture.queried), false)
  assert.equal(await run(() => fixture.presence.some((entry) => entry[0])), false)
  await summary('История для Last.fm').click()
  await action('Предпросмотр · Last.fm').click()
  await panel.locator('.mediaPreview li').first().waitFor()
  assert.equal(await panel.locator('.mediaPreview li').count(), 8)
  assert.equal(await run(() => fixture.queried.epoch), 2)
  assert.equal(await run(() => fixture.saves.length), 0)
  assert(await action('Сохранить CSV').isDisabled())
  await shot('preview')
  await action('Далее').click()
  assert.equal(await panel.locator('.mediaPreview li').count(), 1)
  const consent = panel.getByRole('switch', { name: /Сохранить названия/ })
  await consent.click()
  await run(() => {
    fixture.cancel = true
  })
  await action('Сохранить CSV').click()
  await panel.getByText(/Сохранение отменено/).waitFor()
  assert.equal(await run(() => fixture.state.journal.some((t) => t.exported)), false)
  await run(() => {
    fixture.cancel = false
  })
  await action('Сохранить CSV').click()
  await until(() => fixture.state.journal.filter((t) => t.exported === 1).length === 9)
  const csv = await run(() => fixture.saves.at(-1))
  assert.equal(csv.kind, 'lastfm')
  assert(!/C:|secret|Row 10[0234]\b|launch-/.test(csv.text))
  await action('Предпросмотр · Last.fm').click()
  await panel.getByText(/Новых подходящих/).waitFor()
  await action('Предпросмотр · ListenBrainz').click()
  assert(await action('Сохранить JSON').isDisabled())
  await consent.click()
  await run(() => {
    fixture.fail = true
  })
  await action('Сохранить JSON').click()
  await panel.getByText(/Не удалось сохранить файл/).waitFor()
  await action('Очистить выбор').click()
  await action('Предпросмотр · ListenBrainz').click()
  assert(await action('Сохранить JSON').isDisabled())
  await run(() => {
    fixture.fail = false
  })
  await consent.click()
  await action('Сохранить JSON').click()
  await until(() => fixture.state.journal.filter((t) => t.exported === 3).length === 9)
  const json = await run(() => fixture.saves.at(-1))
  assert.equal(json.kind, 'listenbrainz')
  assert.equal(JSON.parse(json.text).payload.length, 9)
  await summary('История для Last.fm').click()
  console.log(
    'PASS explicit independent previews, consent, pagination, cancellation, retry and per-format receipts',
  )

  await toggle('Показывать трек в Discord').click()
  await run(() => fixture.emit('control', 'toggle'))
  await until(() => fixture.presence.at(-1)?.[1]?.title === 'Row 1')
  const initial = await run(() => fixture.presence.at(-1)[1])
  assert.equal(initial.artist, 'Fixture artist')
  assert.equal(initial.cover, 'https://avatars.yandex.net/get-music-content/100/a.1/400x400')
  assert.equal(await toggle('Показывать обложку Яндекс Музыки').isChecked(), true)
  assert.equal(await run(() => fixture.presence.at(-1)[0]), '1587174823493243142')
  assert.equal(await run(() => fixture.requests.length), 0)
  assert.equal(await run(() => fixture.widgets.length), 0)
  assert(initial.start < initial.end)
  await toggle('Строка песни в Smooth и Windows').click()
  await until(() => fixture.media.at(-1)?.line === 'Test 01?')
  assert.equal(await run(() => fixture.presence.at(-1)[1].line), undefined)
  await toggle('Строка песни в Discord').click()
  await until(() => fixture.presence.at(-1)[1]?.line === 'Test 01?')
  await summary('Файлы для виджетов').click()
  await toggle('Сохранять текущий трек').click()
  await until(() => fixture.widgets.at(-1)?.title === 'Row 1')
  assert.equal(await run(() => fixture.widgets.at(-1).line), '')
  await toggle('Записывать строку песни').click()
  await until(() => !!fixture.widgets.at(-1)?.line)
  await panel.getByRole('textbox', { name: 'Строка', exact: true }).waitFor()
  await until(() => fixture.widgets.at(-1)?.line === 'Test 02' && fixture.presence.at(-1)[1]?.line === 'Test 02')
  assert.equal(await run(() => fixture.media.at(-1).line), 'Test 02')
  assert.equal(await run(() => fixture.requests.length), 1)
  await shot('widgets')
  await summary('Файлы для виджетов').click()
  await summary('Дополнительно').click()
  await panel.getByPlaceholder('ID приложения Discord').fill('123456789012345678')
  await until(() => fixture.presence.at(-1)[0] === '123456789012345678')
  await summary('Дополнительно').click()
  await toggle('Показывать исполнителя').click()
  await until(() => fixture.presence.at(-1)?.[1] && !fixture.presence.at(-1)[1].artist)
  await toggle('Показывать обложку Яндекс Музыки').click()
  await until(() => fixture.presence.at(-1)?.[1]?.title === 'Row 1' && !fixture.presence.at(-1)[1].cover)
  await toggle('Показывать обложку Яндекс Музыки').click()
  await until(() => !!fixture.presence.at(-1)?.[1]?.cover)
  const old = await run(() => fixture.presence.at(-1)[1].end)
  await run(() => fixture.emit('control', 'forward10'))
  await page.waitForFunction((end) => fixture.presence.at(-1)?.[1]?.end <= end - 8, old)
  await until(() => fixture.widgets.at(-1)?.line === 'Test 04' && fixture.media.at(-1)?.line === 'Test 04')
  await toggle('Строка песни в Smooth и Windows').click()
  await until(() => !fixture.media.at(-1).line)
  assert.equal(await run(() => fixture.presence.at(-1)[1].line), 'Test 04')
  await toggle('Строка песни в Discord').click()
  await until(() => !fixture.presence.at(-1)[1].line)
  assert.equal(await run(() => fixture.widgets.at(-1).line), 'Test 04')
  const count = await run(() => fixture.presence.length)
  await page.waitForTimeout(600)
  assert.equal(await run(() => fixture.presence.length), count)
  await summary('Источник для OBS').click()
  await run(() => {
    fixture.hold = true
  })
  await action('Включить до выхода').click()
  await action('Отменить запуск').click()
  await run(() => {
    fixture.hold = false
    fixture.release()
  })
  await until(() => fixture.stopped >= 2)
  assert.equal(await run(() => fixture.updates.length), 0)
  await action('Включить до выхода').click()
  await until(() => fixture.updates.at(-1)?.title === 'Row 1')
  assert.deepEqual(Object.keys(await run(() => fixture.updates.at(-1))).sort(), [
    'artist',
    'duration',
    'position',
    'rate',
    'status',
    'title',
  ])
  await summary('Показать адреса').click()
  await panel.getByRole('textbox', { name: 'Страница для OBS' }).waitFor()
  assert.equal(await run(() => JSON.stringify(fixture.state).includes('fixture-source')), false)
  await shot('source')
  await run(() => fixture.emit('control', 'toggle'))
  await until(() => fixture.updates.at(-1) === null && !fixture.presence.at(-1)?.[1])
  await until(() => fixture.widgets.at(-1)?.status === 'paused' && !fixture.widgets.at(-1).line)
  await run(() => fixture.emit('control', 'next'))
  await until(
    () => fixture.updates.at(-1)?.title === 'Row 2' && fixture.presence.at(-1)?.[1]?.title === 'Row 2',
  )
  assert.equal(await run(() => fixture.presence.at(-1)[1].cover), undefined)
  await nav.getByText('Аккаунт', { exact: true }).click()
  await toggle('Приватное прослушивание').click()
  await until(() => fixture.stopped >= 3 && !fixture.presence.at(-1)?.[0])
  await until(() => fixture.widgets.at(-1) === null)
  await toggle('Приватное прослушивание').click()
  await both()
  await panel.getByText(/Эта запись останется скрытой/).waitFor()
  assert.equal(await run(() => fixture.presence.at(-1)?.[0]), null)
  assert.equal(await run(() => fixture.widgets.at(-1)), null)
  assert.equal(await run(() => fixture.started), 2)
  await run(() => fixture.emit('control', 'next'))
  await until(() => fixture.presence.at(-1)?.[1]?.title === 'Row 3')
  assert.equal(await run(() => fixture.started), 2)
  await toggle('Показывать трек в Discord').click()
  await until(() => !fixture.presence.at(-1)?.[0])
  console.log(
    'PASS muted transport seeking, redacted Discord payloads, OBS start cancellation, pause and private latch',
  )

  await toggle('Показывать трек в Discord').click()
  await until(() => fixture.presence.at(-1)?.[1]?.title === 'Row 3')
  await summary('Источник для OBS').click()
  await action('Включить до выхода').click()
  await until(() => fixture.updates.at(-1)?.title === 'Row 3')
  await run(() => {
    fixture.emit('control', 'forward10')
    sessionStorage.switched = 'yes'
    fixture.emit('account', { uid: '567' })
  })
  await page.locator('.currentTrack .title').getByText('Row 4', { exact: true }).waitFor()
  assert.deepEqual(await run(() => [sessionStorage.obsDetached, sessionStorage.outgoing]), [
    'yes',
    'detached',
  ])
  assert.equal(await run(() => fixture.started), 0)
  assert.equal(await run(() => fixture.presence.some((entry) => entry[0])), false)
  assert.equal(await run(() => fixture.state.journal.length), 0)
  assert.equal(await run(() => sessionStorage.widgetDetached), 'yes')
  assert.equal(await run(() => fixture.widgets.some(Boolean)), false)
  await run(() => sessionStorage.clear())
  console.log(
    'PASS profile switch revokes OBS and Discord without carrying a pending seek into another profile',
  )

  await page.goto(origin + '/?en')
  await page.locator('aside .bottom [aria-label="Settings"]').click()
  await nav.getByText('Integrations', { exact: true }).click()
  await summary('History for Last.fm').click()
  await action('Preview · ListenBrainz').click()
  await panel.locator('.mediaPreview li').first().waitFor()
  for (const width of [780, 380, 320]) {
    await page.setViewportSize({ width, height: 810 })
    await action('Save JSON').scrollIntoViewIfNeeded()
    await shot('width-' + width)
    assert(await panel.evaluate((node) => node.scrollWidth <= node.clientWidth + 1), 'width ' + width)
    if (width < 740)
      assert(
        await page.evaluate(() => {
          const box = (selector) => document.querySelector(selector).getBoundingClientRect()
          return (
            box('footer .currentTrack').bottom <= box('footer .waveSeek').top + 2 &&
            box('.prefsBack').right <= box('.prefsNav .filter').left
          )
        }),
        'non-overlapping mobile player and navigation ' + width,
      )
  }
  await page.setViewportSize({ width: 1080, height: 770 })
  await summary('OBS browser source').click()
  await action('Enable for this session').click()
  await until(() => fixture.updates.length > 0)
  await run(() => {
    fixture.emit('request-close')
    fixture.emit('request-close')
  })
  await until(() => fixture.exited)
  assert.equal(await run(() => fixture.stopped), 1)
  assert.deepEqual(errors, [])
  await page.close()
  console.log('PASS integration settings in English and Russian at widths 320–1080 px')

  const owner = randomUUID()
  const { url } = await source.start(owner)
  const local = new URL(url).origin
  const overlay = await browser.newPage({ viewport: { width: 400, height: 130 }, serviceWorkers: 'block' })
  overlay.setDefaultTimeout(4500)
  await overlay.route('**/*', (route) =>
    new URL(route.request().url()).origin === local ? route.continue() : route.abort(),
  )
  await overlay.routeWebSocket('**/*', (s) => s.close())
  await overlay.goto(url)
  const banner = overlay.locator('main')
  assert(!(await banner.isVisible()))
  source.update(owner, 1, {
    status: 'playing',
    title: '<b>Silent',
    artist: 'Synthetic',
    duration: 80,
    position: 23,
  })
  await banner.waitFor()
  assert.equal(await banner.locator('strong').innerText(), '<b>Silent')
  assert.equal(await banner.locator('b').count(), 0)
  assert(await banner.locator('progress').evaluate((line) => line.value >= 23))
  source.update(owner, 2, null)
  await banner.waitFor({ state: 'hidden' })
  assert.equal(await banner.textContent(), '')
  source.update(owner, 3, { status: 'playing', title: 'Final', artist: 'Synthetic' })
  await banner.waitFor()
  source.stop(owner)
  await banner.waitFor({ state: 'hidden' })
  assert.equal(await banner.textContent(), '')
  console.log('PASS isolated Chromium OBS overlay, text-only rendering and clearing on revoke')
} finally {
  source.stop()
  await browser.close()
}
