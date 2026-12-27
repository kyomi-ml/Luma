import { launch } from './host-test.mjs'
import { mkdirSync, writeFileSync, copyFileSync } from 'node:fs'
import { resolve, join } from 'node:path'
import assert from 'node:assert/strict'
const profile = 'test-' + Date.now()
const dir = resolve('.cache/v05/qa-' + profile, 'nosociety-music/profile/v5')
mkdirSync(dir, { recursive: true })
const sample = resolve('public/sounds/app_open.mp3')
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
// Use pinned local weights in the isolated QA profile when testing a light executable.
if (/-Portable\.exe$/i.test(process.env.TEST_EXE || '')) {
  const models = join(dir, 'models-v1')
  mkdirSync(models, { recursive:true })
  for (const id of ['htdemucs.onnx','encoder_model_quantized.onnx','decoder_model_quantized.onnx'])
    copyFileSync(resolve('models',id), join(models,id))
}
writeFileSync(join(dir, 'files.json'), JSON.stringify({ audio: fixture, clip: sample }))
const opts = { profile, exe: process.env.TEST_EXE, fixed: !!process.env.TEST_FIXED }
await launch(async (p, ctx) => {
  const icon = (title) => p.getByTitle(title, { exact: true }).first().click()
  const click = (name) => p.getByText(name, { exact: true }).first().click()
  const section = (name) => p.locator('.prefsNav nav').getByRole('button', { name, exact: true }).click()
  const esc = () => p.keyboard.press('Escape')
  const responses = []
  p.on('response', r => {
    if (r.request().method() === 'POST' && new URL(r.url()).pathname.endsWith('/split')) {
      responses.push(r.status())
      console.log('Stem processing',r.status())
    }
  })
  p.on('pageerror', (err) => console.log('error', err.message.split('http')[0].slice(0, 100)))
  p.on('console', (e) => {
    if (e.type() === 'error') console.log('console', e.text().split('http')[0].slice(0, 105))
  })
  assert.equal(await p.evaluate(async () => await window.music.call('account')), null)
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
  await click('Решить позже')
  await click('Настройки')
  assert.equal(await p.locator('.prefsNav nav button').count(), 10)
  for (const name of [
    'Звук',
    'Эквалайзер',
    'Эффекты',
    'Вокал',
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
      await p.getByLabel('Звуки интерфейса').uncheck()
      await p.getByLabel('Осциллограмма вместо полосы').check()
    }
    if (name === 'Хранилище') {
      await click('Проверить обновления')
      await p.getByText('Новых версий не найдено').waitFor()
    }
  }
  console.log('PASS 10 sections, profile, EQ test, sound switch, update')
  await click('В плеер')
  await click('Мои файлы')
  await p.locator('.track .artButton').first().click()
  await p.waitForSelector('.mainPlay[aria-label="Пауза"]')
  await p.waitForSelector('.waveSeek.peaks', { timeout: 14000 })
  await p.locator('.mainPlay').click()
  await icon('Инструменты трека')
  await p.locator('dialog').getByText(/^A ·/).click()
  await esc()
  await icon('Мини-плеер')
  await p.waitForSelector('.widgetSeek')
  assert.equal(await p.locator('.islandStatus [role="status"]').innerText(), 'Пауза')
  assert.match(await p.locator('.widgetSeek').getAttribute('aria-valuetext'), /\d+:\d\d \/ 0:12$/)
  await p.locator('.island .mainPlay').click()
  await p.locator('.islandStatus').getByText('Играет').waitFor()
  const started = await p.locator('.widgetSeek').inputValue()
  await p.waitForFunction((v) => Number(document.querySelector('.widgetSeek').value) > Number(v), started)
  await p.locator('.island .mainPlay').click()
  await p.locator('.islandStatus').getByText('Пауза').waitFor()
  await p.waitForTimeout(400)
  await p.screenshot({ path: '.cache/v05/mini.png' })
  await icon('Развернуть плеер')
  await icon('Текст песни')
  await click('Чтение EN → РУ')
  await p
    .getByText('ай лав мьюзик!', { exact: false })
    .or(p.getByText(/лав мьюзик/))
    .first()
    .waitFor()
  await click('Перевести EN → RU')
  await p.getByText('Перевод готов').waitFor({ timeout: 20000 })
  await click('Текст поверх окон')
  await p.waitForTimeout(1400)
  assert.equal(ctx.pages().length, 2)
  await click('Убрать текст')
  await esc()
  console.log('PASS playback, analysis, widget, translation and overlay')
  await click('Настройки')
  await section('Эффекты')
  await p.getByLabel(/Отдельные эффекты/).check()
  await p.getByLabel('Тональность', { exact: true }).fill('2')
  await section('Вокал')
  await p.getByText('Разделить трек', {exact:true}).waitFor()
  await click('Разделить трек')
  await p.getByText('Только голос', { exact: true }).waitFor({ timeout: 260000 })
  assert.deepEqual(responses, [200,200])
  await click('Без вокала')
  assert.equal(await p.locator('.stem input').last().inputValue(), '0')
  await click('Освободить память')
  await click('В плеер')
  await icon('Качество и дубли')
  await click('Дубли')
  await p.getByText(/Похожих групп · [1-9]/).waitFor()
  await click('Плейлисты')
  await click('Папка')
  await p.getByPlaceholder('Название папки').fill('Архив')
  await p.locator('dialog').getByRole('button', { name: 'Создать' }).click()
  assert.equal(await p.getByLabel('Папка', { exact: true }).inputValue(), 'Архив')
  await icon('Визуализатор')
  await click('ТВ')
  await p.locator('.tv').waitFor()
  await esc()

  console.log('PASS mixer, track effects, duplicates, folders, TV')
}, opts)
await launch(async (p) => {
  const saved = await p.evaluate(() => window.music.call('storageRead'))
  assert.equal(saved.settings.sounds, false)
  assert.equal(saved.folders[0], 'Архив')
  assert.equal(saved.trackEq['local-audio'].pitch, 2)
  console.log('PASS restart and saved settings')
}, opts)
