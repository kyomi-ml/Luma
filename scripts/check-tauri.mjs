import { launch } from './host-test.mjs'
import { mkdirSync, writeFileSync } from 'node:fs'
import { resolve, join } from 'node:path'
import assert from 'node:assert/strict'
const profile = 'test-' + Date.now()
const dir = resolve('.cache/v05/qa-' + profile, 'nosociety-music/profile/v5')
mkdirSync(dir, { recursive: true })
const fixture = join(dir, 'fixture.wav')
const silence = Buffer.alloc(44100 * 4 * 12 + 44)
silence.write('RIFF', 0)
silence.writeUInt32LE(silence.length - 8, 4)
silence.write('WAVEfmt ', 8)
silence.writeUInt32LE(16, 16)
silence.writeUInt16LE(1, 20)
silence.writeUInt16LE(2, 22)
silence.writeUInt32LE(44100, 24)
silence.writeUInt32LE(176400, 28)
silence.writeUInt16LE(4, 32)
silence.writeUInt16LE(16, 34)
silence.write('data', 36)
silence.writeUInt32LE(silence.length - 44, 40)
writeFileSync(fixture, silence)
writeFileSync(join(dir, 'files.json'), JSON.stringify({ audio: fixture }))
const opts = { profile, exe: process.env.TEST_EXE, fixed: !!process.env.TEST_FIXED }
await launch(async (p, ctx) => {
  const icon = (title) => p.getByTitle(title, { exact: true }).first().click()
  const click = (name) => p.getByText(name, { exact: true }).first().click()
  const section = (name) => p.locator('.prefsNav nav').getByRole('button', { name, exact: true }).click()
  const esc = () => p.keyboard.press('Escape')
  p.on('pageerror', (err) => console.log('error', err.message.split('http')[0].slice(0, 100)))
  p.on('console', (e) => {
    if (e.type() === 'error') console.log('console', e.text().split('http')[0].slice(0, 105))
  })
  assert.equal(await p.evaluate(async () => await window.music.call('account')), null)
  // Keep the native audio service and profile. Stub the remote release result
  // so this host test never depends on which version is live on GitHub.
  await p.addInitScript(() => {
    let bridge
    Object.defineProperty(window, 'music', {
      get: () => bridge,
      set(api) {
        bridge = {
          ...api,
          async call(name, ...args) {
            if (name === 'checkVersion') return { update: false }
            if (name === 'chart') return []
            return api.call(name, ...args)
          },
        }
      },
    })
  })
  await p.evaluate(async () => {
    const t = {
      id: 'local-audio',
      title: 'Fixture',
      file: 'audio',
      artist: 'Test',
      seconds: 12,
      lyrics: '[00:00.01]Hello my friend!\n[00:03.00]I love music.',
    }
    await window.music.call('storageWrite', {
      files: [t, { ...t, id: 'local-second' }],
      settings: { originals: false, motion: true, quality: 'best', rate: 1, repo: '', updates:false },
    })
  })
  await p.reload()
  await p.locator('.libraryTabs').waitFor()
  if (await p.getByText('Решить позже', { exact: true }).isVisible()) await click('Решить позже')
  await click('Настройки')
  assert.equal(await p.locator('.prefsNav nav button').count(), 9)
  for (const name of [
    'Звук',
    'Эквалайзер',
    'Эффекты',
    'Воспроизведение',
    'Интерфейс',
    'Производительность',
    'Интеграции',
    'Хранилище',
  ]) {
    await section(name)
    await p.locator('.prefHeading h1').getByText(name, { exact: true }).waitFor()
    if (name === 'Звук') {
      await p.waitForTimeout(330)
      await p.screenshot({ path: '.cache/v05/audio.png' })
      await p.getByLabel('Профиль наушников').selectOption({ index: 1 })
      await p.getByLabel('Запомнить профиль для этого устройства').check()
    }
    if (name === 'Эквалайзер') {
      await click('Начать тест')
      for (let i = 0; i < 4; i++) await click('Комфортно')
    }
    if (name === 'Интерфейс') {
      const sounds = p.getByLabel('Звуки интерфейса')
      assert.equal(await sounds.isChecked(), false)
      await sounds.check()
      await sounds.uncheck()
      await p.getByLabel('Живые обложки').check()
    }
    if (name === 'Хранилище') {
      await click('Проверить обновления')
      await p.getByText('Новых версий не найдено').waitFor()
    }
  }
  console.log('PASS 9 sections, profile, EQ test, sound switch, mocked release result')
  await click('В плеер')
  await p.locator('.libraryTabs').getByRole('radio', { name: 'Мои файлы', exact: true }).click()
  await p.locator('.track .artButton').first().click()
  await p.waitForSelector('.mainPlay[aria-label="Пауза"]')
  await p.locator('footer .waveSeek[data-running] svg').waitFor()
  await p.locator('footer .waveSeek input:enabled').waitFor()
  await p.locator('.mainPlay').click()
  await icon('Инструменты трека')
  await p.locator('dialog').getByText('Анализ трека', { exact: true }).click()
  await p.locator('dialog').getByText(/BPM ·/).waitFor({ timeout: 14000 })
  await p.locator('dialog').getByText(/^A ·/).click()
  await esc()
  await p.locator('footer').getByRole('button', { name: 'Открыть трек', exact: true }).click()
  const room = p.locator('.room')
  await room.getByRole('radio', { name: 'Текст', exact: true }).click()
  await room.locator('.lyrics').getByRole('button', { name: 'Hello my friend!' }).click()
  await room.locator('.lyrics button.current').filter({ hasText: 'Hello my friend!' }).waitFor()
  await esc()
  await room.waitFor({ state: 'detached' })
  const more = p.locator('footer [aria-haspopup="menu"]')
  if (await more.isVisible()) await more.click()
  await p.locator('footer [data-player-tool="lyrics"]').click()
  const lyrics = p.locator('[data-panel="lyrics"] .lyrics')
  await lyrics.getByRole('button', { name: 'I love music.', exact: true }).click()
  await lyrics.locator('button.current').filter({ hasText: 'I love music.' }).waitFor()
  await click('Текст поверх окон')
  await p.waitForTimeout(1400)
  assert.equal(ctx.pages().length, 2)
  await click('Убрать текст')
  await esc()
  console.log('PASS playback, analysis, track page, synchronized lyrics, seek and overlay')
  await click('Настройки')
  await section('Эффекты')
  await p.getByLabel(/Отдельные эффекты/).check()
  await p.getByLabel('Тональность', { exact: true }).fill('2')
  await click('В плеер')
  await icon('Качество и дубли')
  await click('Дубли')
  await p.getByText(/Похожих групп · [1-9]/).waitFor()
  await p.locator('.libraryTabs').getByRole('radio', { name: 'Плейлисты', exact: true }).click()
  await click('Папка')
  await p.getByPlaceholder('Название папки').fill('Архив')
  await p.locator('dialog').getByRole('button', { name: 'Создать' }).click()
  assert.equal(await p.getByLabel('Папка', { exact: true }).inputValue(), 'Архив')
  console.log('PASS track effects, duplicates, folders')
}, opts)
await launch(async (p) => {
  const saved = await p.evaluate(() => window.music.call('storageRead'))
  assert.equal(saved.settings.sounds, false)
  assert.equal(saved.folders[0], 'Архив')
  assert.equal(saved.trackEq['local-audio'].pitch, 2)
  console.log('PASS restart and saved settings')
}, opts)
