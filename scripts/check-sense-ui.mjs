import { launch, waitForHost } from './host-test.mjs'
import { silentWave } from './fixture.mjs'
import { mkdirSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { randomUUID } from 'node:crypto'
import assert from 'node:assert/strict'

const profile = 'sense-' + randomUUID()
const root = resolve('.cache/v05/qa-' + profile, 'nosociety-music/profile/v5')
mkdirSync(root, { recursive: true })
const clip = join(root, 'clip.wav')
writeFileSync(clip, silentWave(45))
writeFileSync(join(root, 'files.json'), JSON.stringify({ clip }))
await launch(async (p) => {
  const action = (name) => p.getByRole('button', { name, exact: true })
  await p.addInitScript(() => {
    let bridge
    window.senseCalls = []
    Object.defineProperty(window, 'music', {
      get: () => bridge,
      set(api) {
        bridge = {
          ...api,
          async call(op, ...args) {
            if (op === 'chart') return []
            if (['search', 'stream', 'similar', 'wave'].includes(op)) {
              window.senseCalls.push(op)
              throw Error('Unexpected online request')
            }
            return api.call(op, ...args)
          },
        }
      },
    })
  })
  await p.evaluate(() => window.music.call('storageWrite', {
    files: Array.from({ length: 10 }, (_, i) => ({
      id: 'local-' + i, file: 'clip', title: 'Sample ' + i, artist: 'Band ' + i, seconds: 45,
      genre: i === 9 ? 'Rap' : 'Jazz', bpm: i < 7 ? 78 + i : undefined,
    })),
    settings: { originals: false, updates: false, sounds: false, autoplay: true },
  }))
  await p.reload()
  await p.locator('.homeView').waitFor()
  if (await action('Решить позже').isVisible()) await action('Решить позже').click()
  await action('Открыть Sense').click()
  await p.getByLabel('Запрос Sense').fill('Джаз для работы на 7 минут')
  await action('Собрать микс').click()
  await p.locator('.senseChart').waitFor()
  assert.equal(await p.locator('.senseChart svg circle').count(), 7)
  assert.equal(await p.locator('.senseTracks li').count(), 9)
  assert.equal(await p.locator('.senseTracks').getByText(/Sample 9/).count(), 0)
  assert.deepEqual(await p.evaluate(() => window.senseCalls), [])
  await p.getByLabel('Название сценария').fill('Jazz • QA')
  await action('Сохранить сценарий').click()
  await waitForHost(p, async () => (await window.music.call('storageRead')).settings?.sensePresets?.length === 1)
  await p.reload()
  await p.locator('.senseStrip').getByRole('button', { name: 'Jazz • QA' }).click()
  await p.locator('.mainPlay[aria-label="Пауза"]').waitFor()
  await waitForHost(p, async () => (await window.music.call('storageRead')).queue?.length === 9)
  await p.locator('.mainPlay[aria-label="Пауза"]').click()
  assert.deepEqual(await p.evaluate(() => window.senseCalls), [])
  await action('Открыть Sense').click()
  await action('Удалить сценарий Jazz • QA').click()
  await action('Вернуть «Jazz • QA»').click()
  await p.locator('dialog').getByRole('button', { name: 'Jazz • QA', exact: true }).waitFor()
  console.log('PASS Sense preview, BPM gaps, saved scenario, local playback, deletion and undo')
}, { profile, exe: process.env.TEST_EXE })
