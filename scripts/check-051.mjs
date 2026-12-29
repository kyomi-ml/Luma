import { launch } from './host-test.mjs'
import { silentWave } from './fixture.mjs'
import assert from 'node:assert/strict'
import { mkdirSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
const profile = 'regression-' + Date.now()
const dir = resolve('.cache/v05/qa-' + profile, 'nosociety-music/profile/v5')
mkdirSync(dir, { recursive: true })
const file = join(dir, 'fixture.wav')
writeFileSync(file, silentWave(45))
writeFileSync(join(dir, 'files.json'), JSON.stringify({ clip: file }))
const opts = { profile, exe: process.env.TEST_EXE }
const legacy = process.argv.includes('--baseline')
await launch(async (p) => {
  await p.addInitScript(() => {
    let api
    window.updateCalls = 0
    Object.defineProperty(window, 'music', {
      get: () => api,
      set(v) {
        api = {
          ...v,
          call: async (n, ...args) => {
            if (n === 'search') throw Error('Каталог недоступен')
            if (n === 'chart') return []
            if (n === 'checkVersion') {
              window.updateCalls++
              return { update: false }
            }
            return v.call(n, ...args)
          },
        }
      },
    })
  })
  await p.evaluate(async (old) => {
    const files = Array.from({ length: 1900 }, (_, i) => ({
      id: 'local-' + i,
      file: 'clip',
      artist: 'Fixture',
      title: 'Test ' + i,
      lyrics: 'ж'.repeat(1450),
      seconds: 45,
    }))
    if (old) localStorage.files = JSON.stringify(files)
    else await window.music.call('storageWrite', { files })
  }, legacy)
  await p.reload()
  const click = (title) => p.getByText(title, { exact: true }).first().click()
  const files = () => click('Мои файлы')
  const goBack = () => p.getByTitle('Назад', { exact: true }).first().click()
  const filter = p.locator('input.filter')
  if (!legacy) await click('Решить позже')
  await files()
  await filter.fill('Test')
  await p.locator('main').evaluate((el) => (el.scrollTop = 720))
  await click('Медиатека')
  await goBack()
  await filter.waitFor()
  await p.waitForTimeout(300)
  const back =
    (await filter.inputValue()) === 'Test' && (await p.locator('main').evaluate((el) => el.scrollTop > 650))
  if (!legacy) assert(await filter.evaluate((el) => document.activeElement === el))
  await filter.fill('')
  if (legacy) await p.locator('.track .artButton').nth(3).click()
  else await p.locator('.track[data-track="local-3"] .artButton').click()
  await p.locator('.sourceInfo').waitFor()
  await p.locator('.sourceInfo').click()
  await click('Качество')
  const audio = (await p.getByLabel('Качество Яндекс Музыки').count()) === 1
  await goBack()
  const input = p.locator('form.search input')
  await input.fill('Test 1577')
  await input.press('Enter')
  await p.waitForTimeout(500)
  const local = await p.locator('main .track .title').allTextContents()
  await p.waitForTimeout(4200)
  const updates = await p.evaluate(() => window.updateCalls)
  await p.reload()
  await p.waitForSelector('main')
  const state = await p.evaluate(
    async (old) =>
      old
        ? { queue: JSON.parse(localStorage.queue), position: JSON.parse(localStorage.position) }
        : window.music.call('storageRead'),
    legacy,
  )
  const results = { back, audio, local, updates, queue: state.queue.length, position: state.position }
  console.log(legacy ? 'baseline' : 'candidate', results)
  if (!legacy) {
    assert(state.queue.every((t, i) => t.id === 'local-' + i && t.lyrics.length === 1450))
    assert.equal(state.resume?.id, 'local-3')
    assert(state.resume.time >= 1)
    assert.deepEqual(results, {
      back: true,
      audio: true,
      local: ['Test 1577'],
      updates: 1,
      queue: 1900,
      position: 3,
    })
  }
}, opts)
