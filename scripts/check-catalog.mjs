import { launch } from './host-test.mjs'
import assert from 'node:assert/strict'

// Use the real UI. Replace network responses and fire only the update scheduler's 24-hour timer.
await launch(
  async (p) => {
    await p.addInitScript(() => {
      let api
      window.updateCalls = 0
      const interval = window.setInterval.bind(window)
      window.setInterval = (fn, delay, ...args) => {
        if (delay === 86400000) window.daily = fn
        return interval(fn, delay, ...args)
      }
      Object.defineProperty(window, 'music', {
        get: () => api,
        set(v) {
          api = {
            ...v,
            call: async (method, ...args) => {
              if (method === 'checkVersion') {
                window.updateCalls++
                return { update: false }
              }
              if (method === 'search') {
                if (args[0] === 'first')
                  await new Promise((resolve) => {
                    window.finishFirst = resolve
                  })
                return { tracks: [{ id: args[0], title: args[0], artist: 'Test' }] }
              }
              return v.call(method, ...args)
            },
          }
        },
      })
    })
    await p.evaluate(() =>
      window.music.call('storageWrite', { settings: { originals: false, updates: true } }),
    )
    await p.reload()
    const input = p.locator('form.search input')
    await input.fill('first')
    await input.press('Enter')
    await p.waitForFunction(() => !!window.finishFirst)
    await input.fill('second')
    await input.press('Enter')
    await p.locator('main .track .title').filter({ hasText: 'second' }).waitFor()
    await p.evaluate(() => window.finishFirst())
    await p.waitForFunction(() => window.updateCalls === 1)
    assert.deepEqual(await p.locator('main .track .title').allTextContents(), ['second'])
    assert.equal(
      await p.evaluate(() => {
        window.daily()
        return window.updateCalls
      }),
      2,
    )
    await p.evaluate(() =>
      window.music.call('storageWrite', { settings: { originals: false, updates: false } }),
    )
    await p.reload()
    await p.waitForSelector('main')
    await p.waitForTimeout(4300)
    assert.equal(await p.evaluate(() => window.updateCalls), 0)
    await p.getByText('Настройки', { exact: true }).first().click()
    await p.locator('.prefsNav nav').getByRole('button', { name: 'Хранилище', exact: true }).click()
    await p.getByText('Проверить обновления', { exact: true }).click()
    await p.getByText('Новых версий не найдено').waitFor()
    assert.equal(await p.evaluate(() => window.updateCalls), 1)
    console.log('PASS out-of-order results, startup, daily callback, saved opt-out and manual check')
  },
  { exe: process.env.TEST_EXE },
)
