import manifest from '../package.json' with { type: 'json' }
import { launch, waitForHost } from './host-test.mjs'
import { silentWave } from './fixture.mjs'
import { mkdirSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { randomUUID } from 'node:crypto'
import assert from 'node:assert/strict'
const profile = 'player-100-' + randomUUID()
const root = resolve('.cache/v05/qa-' + profile, 'nosociety-music/profile/v5')
mkdirSync(root, { recursive: true })
const paths = {}
for (const key of ['a', 'b']) {
  paths[key] = join(root, key + '.wav')
  writeFileSync(paths[key], silentWave(key === 'a' ? 34 : 49))
}
writeFileSync(join(root, 'files.json'), JSON.stringify(paths))
const files = Array.from({ length: 60 }, (_, i) => ({
  id: 'local-' + i,
  file: i ? 'b' : 'a',
  artist: 'Fixture',
  title: 'Запись ' + i,
  seconds: i ? 49 : 34,
  lyrics: '[00:00.01]Строка для проверки',
}))
const state = {
  files,
  settings: { sounds: false, originals: false, updates: false },
  edits: { 'local-0': { file: 'b', seconds: 49, filename: 'Версия B' } },
  queue: [files[0], files[1]],
  position: 0,
}
const read = (p) => p.evaluate(() => window.music.call('storageRead'))
const button = (p, name) => p.getByRole('button', { name, exact: true })
await launch(
  async (p) => {
    p.on('pageerror', (err) => console.log('ERROR', err.message, err.stack?.slice(0, 440)))
    try {
      assert.equal(await p.evaluate(() => window.__TAURI__.app.getVersion()), manifest.version)
      await p.evaluate((s) => window.music.call('storageWrite', s), state)
      await p.reload()
      await p.locator('main').waitFor()
      if (await button(p, 'Решить позже').isVisible()) await button(p, 'Решить позже').click()
      await assert.rejects(p.evaluate(() => window.music.call('cloud', { op: 'owned' })))
      await p.locator('aside').getByRole('radio', { name: 'Мои файлы', exact: true }).click()
      const first = p.locator('.track[data-track="local-0"]')
      await first.getByTitle('Ещё', { exact: true }).click()
      await button(p, 'Версия трека').click()
      const clip = p.locator('.comparison')
      await clip.getByLabel('Начало, с').fill('40')
      await button(clip, 'A').click()
      await clip.getByText(/короче выбранного/).waitFor()
      await clip.getByLabel('Начало, с').fill('4')
      await clip.getByLabel('Сдвиг B, с').fill('2')
      await button(clip, 'A').click()
      await clip.getByText(/Играет A/).waitFor()
      await button(clip, 'B').click()
      await clip.getByText(/Играет B/).waitFor()
      await button(clip, 'Выбрать B').click()
      await p.waitForFunction(
        async () => (await window.music.call('storageRead')).choices?.['local-0'] === 'custom',
      )
      const after = await read(p)
      assert.equal(after.edits['local-0'].compareOffset, 2)
      assert.deepEqual(
        after.queue.map((t) => t.id),
        state.queue.map((t) => t.id),
      )
      console.log('PASS short A, switch clips, B offset and profile preference, queue preserved')
      await first.locator('.artButton').click()
      await p.locator('.mainPlay[aria-label="Пауза"]').waitFor()
      const main = p.locator('main')
      const top = await main.evaluate((n) => {
        n.scrollTop = 720
        return n.scrollTop
      })
      assert(top > 0)
      await button(p.locator('footer'), 'Открыть трек').click()
      const room = p.locator('.room')
      await room.waitFor()
      assert.deepEqual(await room.locator('.roomBar [role="radio"]').allTextContents(), ['Обложка', 'Винил', 'Текст'])
      for (const name of ['Винил', 'Текст', 'Обложка']) {
        await room.getByRole('radio', { name, exact: true }).click()
        if (name === 'Текст') await room.locator('.lyricView').getByText('Строка для проверки').waitFor()
        if (name === 'Винил') {
          const deck = room.locator('button.turntable')
          await room.locator('.turntable[data-spin=on]').waitFor()
          await waitForHost(p, async () => (await window.music.call('storageRead')).settings?.stage === 'Винил')
          const disc = await deck.locator('.discPlatter').boundingBox()
          const trackTitle = await room.locator('.roomInfo h1').boundingBox()
          assert(disc.width >= 160 && Math.abs(disc.width - disc.height) < 1, 'Visible circular record')
          assert(disc.y + disc.height <= trackTitle.y && disc.y > 0, 'Record fits above track title')
          const rotation = () => deck.locator('.discLabel').evaluate(el => getComputedStyle(el).transform)
          const moving = await rotation()
          await p.waitForFunction(
            (initial) => {
              const label = document.querySelector('.turntable[data-spin=on] .discLabel')
              return label && getComputedStyle(label).transform !== initial
            },
            moving,
            { timeout: 3000 },
          )
          assert.notEqual(await rotation(), moving)
          await deck.click()
          await room.locator('.turntable[data-spin=off]').waitFor()
          await p.waitForTimeout(100)
          const paused = await rotation()
          await p.waitForTimeout(180)
          assert.equal(await rotation(), paused)
          await deck.press('Enter')
          await room.locator('.turntable[data-spin=on]').waitFor()
          await p.emulateMedia({ reducedMotion: 'reduce' })
          await room.locator('.turntable[data-spin=off]').waitFor()
          assert.equal(await rotation(), 'none')
          await p.emulateMedia({ reducedMotion: 'no-preference' })
          await room.locator('.turntable[data-spin=on]').waitFor()
          console.log('PASS vinyl playback, keyboard, pause, persistence and reduced motion')
        }
      }
      await p.keyboard.press('F11')
      await p.locator('.windowBtns .expand[aria-pressed=true]').waitFor()
      await p.waitForTimeout(3100)
      for (const control of ['.libraryTabs', '.roomBar', 'footer .mainPlay']) {
        assert(await p.locator(control).isVisible(), control)
        assert.equal(await p.locator(control).evaluate((el) => getComputedStyle(el).opacity), '1')
      }
      await button(p, 'Выйти из полноэкранного режима').click()
      await p.locator('.windowBtns .expand[aria-pressed=false]').waitFor()
      await p.keyboard.press('Escape')
      await room.waitFor({ state: 'detached' })
      await p.waitForTimeout(1050)
      assert(Math.abs((await main.evaluate((n) => n.scrollTop)) - top) < 3)
      await p.locator('.mainPlay[aria-label="Пауза"]').click()
      console.log('PASS room modes and full screen, playback, scroll after Escape + 1s')
      await button(p.locator('aside'), 'Настройки').click()
      await p.getByText('Облако noctlume', { exact: true }).waitFor()
      await p.getByText('Интерфейс', { exact: true }).first().click()
      await p.getByLabel('Палитра').selectOption('silver')
      await p.getByLabel(/Прозрачность стекла/).fill('37')
      await waitForHost(p, async () => (await window.music.call('storageRead')).settings?.glass === 37)
      await p.reload()
      await p.locator('.shell[data-palette="silver"]').waitFor()
      assert.equal((await read(p)).settings?.glass, 37)
      console.log('PASS service authorization guard, account, silver palette and intensity restart')
    } catch (e) {
      await p.screenshot({ path: '.cache/player100-failure.png' })
      throw e
    }
  },
  { profile, exe: process.env.TEST_EXE },
)
