import assert from 'node:assert/strict'
import { join } from 'node:path'
import { writeFileSync } from 'node:fs'
import { origin, serve } from '../web-audio-fixture.mjs'
import { silentWave } from '../fixture.mjs'
import { byteRange } from '../../cloud/input.mjs'
import { sleeves } from './art.mjs'

function bridge() {
  const songs = [
    'Затмение',
    'Спираль',
    'Прилив',
    'Тихий перевал',
    'Гравитация',
    'Эхо',
    'Северный луч',
    'Предел',
    'Параллели',
    'Меридиан',
    'Фаза',
    'Дальний берег',
    'Частоты',
    'Контур',
    'Зимняя ночь',
    'Радиоволны',
    'В зените',
    'Свет и тень',
    'Блики',
    'Орбита',
    'Белый шум',
    'Лёд',
    'Равновесие',
    'Туман',
  ]
  const artists = ['Линия света', 'Полюс 17', 'Студия льда', 'Горизонт 04', 'Шум планет', 'Северный свет']
  const files = songs.map((title, i) => ({
    id: 'local-song' + i,
    file: 'song' + i,
    title,
    artist: artists[i % 6],
    seconds: 223,
    album: 'Геометрия ночи',
    genre: 'Electronic',
    bpm: [110, 95, 88, 102, 124, 111, 118, 98, 90, 121, 99, 128][i % 12],
    cover: 'nm://app/files/art' + (i % 12),
  }))
  const now = new Date()
  const journal = Array.from({ length: 92 }, (_, d) =>
    Array.from({ length: [15, 23, 8, 29, 19, 12, 24, 17][d % 8] }, (_, n) => ({
      ...files[(n + d * 3) % 24],
      at: +new Date(now.getFullYear(), now.getMonth(), now.getDate() - d, 20 - (n % 12), (n * 7) % 59),
    })),
  )
    .flat()
    .sort((a, b) => b.at - a.at)
  const state = {
    settings: {
      language: 'ru',
      sounds: false,
      updates: false,
      originals: false,
      resume: true,
      motion: true,
      eco: false,
      vinylFinish: 'silver',
      vinylArtwork: true,
      senseLast: files.slice(0, 8).map((t) => t.id),
    },
    files,
    journal,
    queue: files,
    position: 0,
    resume: { id: files[0].id, time: 52 },
    history: files.map((t, i) => ({ ...t, at: Date.now() - i * 360000 })),
    likes: files.slice(0, 7),
    lists: ['Ночной маршрут', 'Тихая электроника', 'Первый снег', 'Сила притяжения', 'За городом', 'Ритм утра'].map(
      (title, i) => ({
        kind: 'list',
        title,
        id: 'p' + i,
        tracks: files.slice(i + 1),
        cover: files[(i + 7) % 12].cover,
      }),
    ),
    homeLayout: {
      start: 'home',
      order: ['wave', 'recent', 'sense', 'replay', 'lists', 'files'],
      hidden: ['albums', 'chart', 'repeat', 'resume', 'releases'],
    },
    eq: {
      bands: 12,
      auto: true,
      limiter: true,
      effect: 'Без эффекта',
      preamp: 0,
      gains: [4, 3, 2, 0, -2, -1, 1, 3, 4, 4, 3, 2],
      peq: [
        { hz: 85, db: 5.5, q: 0.9 },
        { hz: 340, db: -6, q: 1.4 },
        { hz: 1800, db: -3, q: 1.05 },
        { hz: 5300, db: -3.2, q: 1.3 },
        { hz: 11500, db: 4.1, q: 0.9 },
      ],
    },
  }
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen() {} },
    core: {
      async invoke(_, { name, args }) {
        switch (name) {
          case 'init':
            return location.origin + '/'
          case 'profileOpen':
            return { epoch: 1, name: 'Луна', people: [], shared: [], groups: {}, unowned: [] }
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite':
            Object.assign(state, args[0].value)
            return
          case 'listenSummary': {
            const { from, to } = args[0]
            return { ms: journal.reduce((n, t, i) => n + (t.at >= from && t.at < to ? (196 - (i % 65)) * 1000 : 0), 0) }
          }
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'chart':
            return []
          case 'device':
            return { id: 'audio', name: 'Стерео' }
          case 'cloud':
            return { connected: false, cached: [], local: [] }
          default:
            return null
        }
      },
    },
  }
}

export async function record(browser, { work, version }) {
  const page = await browser.newPage({
    viewport: { width: 1330, height: 875 },
    deviceScaleFactor: 2,
    serviceWorkers: 'block',
  })
  const file = (name) => join(work, 'shots', name + '.jpg')
  const art = (await page.evaluate(sleeves)).map((s) => Buffer.from(s.split(',')[1], 'base64'))
  for (const [i, png] of art.entries()) writeFileSync(join(work, 'shots', 'art' + i + '.png'), png)
  const wav = silentWave(223)
  const errors = []
  page.on('pageerror', (e) => {
    errors.push(e.message)
    console.error(e.message)
  })
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (s) => s.close())
  await page.route(origin + '/files/*', (route) => {
    const req = route.request()
    const img = req.url().match(/art(\d+)$/)
    if (img) return route.fulfill({ contentType: 'image/png', body: art[+img[1]] })
    const range = req.headers().range
    const { start, end } = byteRange(range, wav.length)
    const headers = { 'accept-ranges': 'bytes' }
    if (range) headers['content-range'] = 'bytes ' + start + '-' + end + '/' + wav.length
    return route.fulfill({
      status: range ? 206 : 200,
      contentType: 'audio/wav',
      headers,
      body: wav.subarray(start, end + 1),
    })
  })
  await page.addInitScript(bridge)
  await page.clock.setFixedTime(new Date('2026-12-27T21:40:00'))
  page.setDefaultTimeout(7500)
  await page.goto(origin)
  const locate = (s) => page.locator(s)
  const pause = (n) => page.waitForTimeout(n)
  const btn = (name, scope = page) => scope.getByRole('button', { name, exact: true })
  const click = async (target) => {
    await (typeof target === 'string' ? btn(target) : target).click()
    await page.mouse.move(715, 22)
  }
  const snap = async (name) => page.screenshot({ path: file(name), type: 'jpeg', quality: 96 })
  const still = async (name, ...elements) => {
    await pause(460)
    assert(!/[a-z]:[\\/]|https?:\/\//i.test(await locate('body').innerText()))
    await snap(name)
    const boxes = await page.evaluate(
      (list) =>
        Object.fromEntries(
          list.map((sel) => {
            const { x, y, width, height } = document.querySelector(sel).getBoundingClientRect()
            return [sel, [x + width / 2, y + height / 2, width, height].map(Math.round)]
          }),
        ),
      elements,
    )
    console.log(name, JSON.stringify(boxes))
  }
  await locate('.homeView').waitFor()
  await pause(750)
  assert((await locate('.shelfGrid img').evaluateAll((nodes) => nodes.filter((n) => n.naturalWidth).length)) >= 6)
  await still('start', '.mainPlay', '.hero', '.shelfGrid')
  await click(locate('.mainPlay'))
  await locate('.mainPlay[aria-label="Пауза"]').waitFor()
  await still('home', '.mainPlay')
  await click('Открыть Sense')
  await click('Дорога')
  await still('prompt', '.senseBody')
  await click('Собрать микс')
  await locate('.senseChart').waitFor()
  await still('sense', '.senseChart', '.senseBody')
  await page.keyboard.press('Escape')
  await locate('.weekReport').evaluate((el) => el.scrollIntoView({ block: 'center', behavior: 'instant' }))
  await still('week', '.weekReport', '.weekSummary')
  await click(locate('.weekSummary'))
  await locate('.replay canvas[role=img]').waitFor()
  await still('replay', '.replay canvas[role=img]')
  const card = await locate('.replay canvas[role=img]').evaluate((el) => el.toDataURL())
  writeFileSync(join(work, 'shots', 'card.png'), Buffer.from(card.split(',')[1], 'base64'))
  await page.keyboard.press('Escape')
  await click(locate('aside').getByRole('radio', { name: 'Мои файлы', exact: true }))
  await still('files')
  await click(btn('Настройки', locate('aside')))
  await click(btn('Эквалайзер', locate('.prefsNav nav')))
  await still('eq')
  await click(locate('.parametricEQ summary'))
  await locate('.peqResponse').waitFor()
  await locate('.parametricEQ').evaluate((el) => el.scrollIntoView({ block: 'center', behavior: 'instant' }))
  await click(locate('.peqBands button').nth(2))
  await still('before', '.parametricEQ', '.peqResponse', '.peqControl:nth-of-type(2)')
  // Drive the application control to get the real graph at every gain.
  for (let i = 0; i <= 36; i++) {
    await locate('.parametricEQ input[type=range]')
      .nth(1)
      .fill(String(Math.round((-3 + (10.5 * i) / 36) * 10) / 10))
    await snap('gain' + i)
  }
  await still('peq', '.parametricEQ', '.peqResponse')
  await click(locate('.prefsBack'))
  await click('Открыть трек')
  await click(locate('.room').getByRole('radio', { name: 'Винил', exact: true }))
  await locate('.turntable[data-spin=on]').waitFor()
  await still('vinyl', '.discPlatter', '.deckInner', '.discLabel')
  // Step the native 33 1/3 RPM CSS animation at the output frame rate.
  for (let i = 0; i < 54; i++) {
    await locate('.discLabel').evaluate((label, frame) => {
      const spin = label.getAnimations().find((a) => a.animationName === 'platterRotation')
      spin.pause()
      spin.currentTime = (frame * 1000) / 30
    }, i)
    await snap('spin' + i)
  }
  await page.close()
  assert.deepEqual(errors, [])
  writeFileSync(join(work, 'capture.json'), JSON.stringify({ version, width: 1330, height: 875, dpr: 2 }))
}
