// Windows only. Run after building release/noctlume-x64. No personal profile or live catalog.
import { chromium } from 'playwright-core'
import { launch } from './host-test.mjs'
import { silentWave } from './fixture.mjs'
import { sleeves } from './preview/art.mjs'
import { copyFileSync, mkdirSync, writeFileSync, readFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { randomUUID } from 'node:crypto'
import assert from 'node:assert/strict'

const work = resolve('.cache/preview-work')
const out = resolve('docs/media')
for (const dir of [work, out, join(work, 'frames')]) mkdirSync(dir, { recursive: true })

const browser = await chromium.launch({ channel: 'chrome', headless: true })
try {
  const page = await browser.newPage()
  if (!process.argv.includes('--render')) await capture(await page.evaluate(sleeves))
  if (!process.argv.includes('--capture')) {
    const { render } = await import('./preview/render.mjs')
    const shots = JSON.parse(readFileSync(join(work, 'shots.json')))
    assert.equal(shots.version, JSON.parse(readFileSync('package.json')).version, 'Record the current build')
    const film = await render(page, work, out, shots)
    if (film && !process.argv.includes('--gif')) {
      const { finish } = await import('./preview/audio.mjs')
      finish(work, out)
    }
  }
} finally {
  await browser.close()
}

async function capture(art) {
  const profile = 'reel-' + randomUUID()
  const root = resolve('.cache/v05/qa-' + profile)
  const v5 = join(root, 'nosociety-music/profile/v5')
  const bin = join(work, 'bin')
  for (const dir of [v5, bin]) mkdirSync(dir, { recursive: true })
  const src = resolve('release/noctlume-x64')
  for (const file of ['noctlume.exe', 'noctlume-output.exe', 'node.exe', 'dpapi.node'])
    copyFileSync(join(src, file), join(bin, file))
  // Only the disposable service copy has this network guard. The original host stays untouched.
  copyFileSync(join(src, 'service.cjs'), join(bin, 'runtime.cjs'))
  writeFileSync(
    join(bin, 'service.cjs'),
    [
      'globalThis.fetch = async (url) => {',
      ' if (String(url).includes("/landing3/chart")) return Response.json({result:{chart:{tracks:[]}}})',
      ' throw Error("Offline preview")',
      '}',
      'require("./runtime.cjs")',
    ].join('\n'),
  )
  const files = {}
  const titles = [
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
  ]
  const artists = ['Линия света', 'Полюс 17', 'Студия льда', 'Горизонт 04', 'Шум планет', 'Северный свет']
  const tracks = titles.map((title, i) => {
    const file = 'demo' + i
    const cover = 'art' + i
    const seconds = 188 + i * 5
    files[file] = join(root, title + '.wav')
    files[cover] = join(root, cover + '.png')
    writeFileSync(files[file], silentWave(seconds))
    writeFileSync(files[cover], Buffer.from(art[i].split(',')[1], 'base64'))
    return {
      id: 'local-' + file,
      file,
      title,
      artist: artists[i % 6],
      seconds,
      album: 'Геометрия ночи',
      cover: 'nm://app/files/' + cover,
    }
  })
  writeFileSync(join(v5, 'files.json'), JSON.stringify(files))
  const state = {
    settings: { originals: false, updates: false, motion: true, resume: true, eco: false },
    files: tracks,
    queue: tracks,
    position: 0,
    resume: { id: tracks[0].id, time: 58 },
    history: tracks.map((t, i) => ({ ...t, at: Date.now() - i * 54000 })),
    likes: tracks.slice(0, 5),
    lists: [
      'Ночной маршрут',
      'Тихая электроника',
      'Первый снег',
      'Сила притяжения',
      'За городом',
      'Ритм утра',
    ].map((title, i) => ({
      kind: 'list',
      title,
      id: 'playlist' + i,
      tracks: tracks.slice(i + 1),
      cover: tracks[(i + 7) % 12].cover,
    })),
    homeLayout: {
      start: 'home',
      order: ['wave', 'recent', 'lists', 'files'],
      hidden: ['albums', 'chart', 'repeat', 'resume', 'releases'],
    },
  }
  await launch(
    async (p, ctx) => {
      await p.route(/^https?:\/\/(?!tauri\.localhost|127\.0\.0\.1)/, (r) => r.abort())
      const cdp = await ctx.newCDPSession(p)
      await cdp.send('Emulation.setDeviceMetricsOverride', {
        width: 1330,
        height: 875,
        deviceScaleFactor: 1,
        mobile: false,
      })
      const version = await p.evaluate(() => window.__TAURI__.app.getVersion())
      assert.equal(version, JSON.parse(readFileSync('package.json')).version, 'Run package:win first')
      console.log('Recording', version)
      const call = (...args) => p.evaluate((args) => window.music.call(...args), args)
      await call('importSelected', { groups: [], files: true })
      await call('storageWrite', state)
      await p.reload()
      await p.locator('.homeView').waitFor()
      const sleep = (ms) => p.waitForTimeout(ms)
      const btn = (name) => p.getByRole('button', { name, exact: true })
      const nav = (name) => p.locator('aside').getByRole('radio', { name, exact: true })
      const click = async (target) => {
        const t = typeof target === 'string' ? btn(target) : target
        await t.hover()
        await sleep(190)
        await t.click()
        await p.mouse.move(680, 78)
      }
      const shot = async (name) => {
        const content = await p.locator('body').innerText()
        assert(!/[a-z]:[\\/]|https?:\/\//i.test(content), 'Unexpected path or URL on screen')
        await p.screenshot({ path: join(out, name + '.png') })
        console.log(name)
      }
      await p.mouse.move(680, 78)
      await sleep(1500)
      await p.screenshot({ path: join(work, 'before.png') })
      assert(
        (await p
          .locator('.shelfGrid img')
          .evaluateAll((nodes) => nodes.filter((n) => n.naturalWidth > 0).length)) >= 6,
        'Missing cover art',
      )
      const frames = [],
        clips = []
      let prev = 0
      cdp.on('Page.screencastFrame', ({ data, sessionId }) => {
        cdp.send('Page.screencastFrameAck', { sessionId }).catch(() => {})
        const now = Date.now()
        if (now - prev < 23) return
        prev = now
        writeFileSync(join(work, 'frames', frames.length + '.jpg'), Buffer.from(data, 'base64'))
        frames.push(now)
      })
      await cdp.send('Page.startScreencast', {
        format: 'jpeg',
        quality: 94,
        maxWidth: 1330,
        maxHeight: 875,
        everyNthFrame: 1,
      })
      await sleep(350)
      const scene = async (name, action) => {
        const start = Date.now(),
          n = frames.length
        await action()
        await sleep(Math.max(550, 4460 - (Date.now() - start)))
        clips.push({ name, start, end: Date.now() })
        console.log(name, frames.length - n, 'frames')
      }
      try {
        await scene('home', async () => {
          await sleep(650)
          await click(p.locator('.mainPlay'))
          await p.locator('.mainPlay[aria-label="Пауза"]').waitFor()
          await sleep(1700)
          await shot('home')
        })
        await scene('layout', async () => {
          await click('Настроить главную')
          await sleep(1150)
          await click('Выше · Недавно слушали')
          await sleep(1300)
          await click('Отмена')
        })
        await scene('collection', async () => {
          await click(nav('Мои файлы'))
          await sleep(1450)
          await shot('library')
          await click(nav('Главная'))
        })
        await scene('queue', async () => {
          await click('Очередь')
          await sleep(700)
          const rows = p.locator('.qRow button[title].grow')
          await click(btn('Играть следующим').first())
          assert.equal(await rows.nth(1).getAttribute('title'), tracks[2].title)
          await sleep(540)
          await click(rows.nth(1))
          await sleep(850)
          assert.equal(await p.locator('.qRow.selected .names strong').innerText(), tracks[2].title)
          await shot('queue')
          await click('Закрыть панель')
        })
        await scene('sound', async () => {
          await click('Эквалайзер')
          await sleep(830)
          await click(p.getByText('12 полос', { exact: true }))
          await sleep(550)
          await p.getByLabel('Пресет', { exact: true }).selectOption({ index: 3 })
          await sleep(800)
          await shot('sound')
          await p.keyboard.press('Escape')
        })
        await scene('focus', async () => {
          await click('Открыть трек')
          await sleep(1350)
          await click('Следующий')
        })
      } finally {
        await cdp.send('Page.stopScreencast')
        await p.screenshot({ path: join(work, 'after.png') })
        writeFileSync(join(work, 'shots.json'), JSON.stringify({ frames, clips, version }))
      }
    },
    { profile, exe: join(bin, 'noctlume.exe') },
  )
}
