import { launch } from './host-test.mjs'
import { randomUUID } from 'node:crypto'
import { mkdirSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import assert from 'node:assert/strict'

// Only invalid bytes cross into the real native service. A test double supplies device events below.
const profile = 'direct-' + randomUUID()
const root = resolve('.cache/v05/qa-' + profile, 'nosociety-music/profile/v5')
mkdirSync(root, { recursive: true })
const file = join(root, 'invalid.wav')
writeFileSync(file, 'invalid WAV fixture')
writeFileSync(join(root, 'files.json'), JSON.stringify({ bad: file }))
await launch(
  async (p) => {
    p.setDefaultTimeout(16000)
    const button = (name) => p.getByRole('button', { name, exact: true })
    const failed = await p.evaluate(async () => {
      try {
        await window.music.call('directStart', crypto.randomUUID(), 'bad', 'test', 0, 0)
        return false
      } catch (e) {
        return e.message.includes('стереофайл WAV')
      }
    })
    assert(failed, 'Invalid WAV must be rejected before opening an audio endpoint')
    console.log('PASS real bridge rejection for an invalid local WAV')
    await p.addInitScript(() => {
      const listeners = new Set()
      let bridge
      let session
      let frame = 0
      let playing = false
      let gain = 0
      window.directActions = []
      const state = (data) => {
        for (const f of listeners) f('directState', { session, ...data })
      }
      window.finishDirect = () => state({ reason: 'ended' })
      Object.defineProperty(window, 'music', {
        get: () => bridge,
        set(api) {
          bridge = {
            ...api,
            events(listener) {
              listeners.add(listener)
              const off = api.events(listener)
              return () => {
                off()
                listeners.delete(listener)
              }
            },
            async call(op, ...args) {
              if (op === 'chart') return []
              if (op === 'device') return { id: 'test', name: 'Mock PCM' }
              if (!op.startsWith('direct')) return api.call(op, ...args)
              window.directActions.push([op, ...args])
              if (op === 'directStart') {
                session = args[0]
                gain = args[4]
                return {
                  session,
                  wave: { rate: 48000, bits: 24, valid: 24, frame: 0, frames: 480000 },
                  format: { device: 'Mock PCM', bits: 32, valid: 24, frames: 768, periodMs: 16, rate: 48000 },
                }
              }
              if (op === 'directControl') {
                if (args[1] === 'play') playing = true
                if (args[1] === 'pause') playing = false
                if (args[1] === 'seek') frame = args[2] * 48000
                if (args[1] === 'gain') gain = args[2]
                state({ playing, frame, gain })
              }
              return true
            },
          }
        },
      })
    })
    await p.evaluate(async () => {
      const track = { id: 'local-bad', file: 'bad', title: 'Direct fixture', artist: 'Fixture', seconds: 10 }
      await window.music.call('storageWrite', {
        files: [track],
        queue: [track],
        position: 0,
        volume: 0.9,
        settings: {
          originals: false,
          sounds: false,
          updates: false,
          lastSoundOutput: 'test',
          autoplay: true,
        },
      })
    })
    await p.reload()
    await p.locator('.homeView').waitFor()
    if (await button('Решить позже').isVisible()) await button('Решить позже').click()
    await p.locator('aside').getByRole('button', { name: 'Настройки', exact: true }).click()
    await p.locator('.prefsNav nav').getByRole('button', { name: 'Звук', exact: true }).click()
    const prepare = button('Подготовить WASAPI Direct')
    await prepare.click()
    await p.getByText(/Убавьте громкость на наушниках/).waitFor()
    await p
      .locator('section[aria-label="WASAPI Direct"]')
      .getByRole('button', { name: 'Отмена', exact: true })
      .click()
    assert.deepEqual(await p.evaluate(() => window.directActions), [])
    const begin = async () => {
      await prepare.click()
      await button('Начать прямой вывод').click()
      await p.locator('.signalPath').getByText('Запущен', { exact: true }).waitFor()
    }
    await begin()
    assert.match(await p.locator('.signalPath').innerText(), /Mock PCM/)
    assert.equal((await p.evaluate(() => window.directActions[0]))[5], 0.25)
    await p.locator('.mainPlay').click()
    await p.locator('.signalPath').getByText('Пауза', { exact: true }).waitFor()
    await p.locator('.mainPlay').click()
    await p.locator('.signalPath').getByText('Запущен', { exact: true }).waitFor()
    await button('Остановить WASAPI Direct').click()
    await prepare.waitFor()
    assert.equal(await p.locator('.mainPlay').getAttribute('aria-label'), 'Играть')
    await begin()
    await p.evaluate(() => window.finishDirect())
    await prepare.waitFor()
    assert.equal(await p.locator('.mainPlay').getAttribute('aria-label'), 'Играть')
    assert.equal(
      await p.evaluate(() => window.directActions.filter(([name]) => name === 'directStart').length),
      2,
    )
    console.log(
      'PASS Direct UI with mock device, explicit confirmation, cancel, volume cap, pause, stop and no autoplay',
    )
  },
  { profile, exe: process.env.TEST_EXE },
)
