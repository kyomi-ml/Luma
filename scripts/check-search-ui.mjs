import { launch } from './host-test.mjs'
import assert from 'node:assert/strict'

await launch(
  async (p) => {
    await p.addInitScript(() => {
      let bridge
      window.catalogCalls = []
      Object.defineProperty(window, 'music', {
        get: () => bridge,
        set(api) {
          bridge = {
            ...api,
            async call(op, ...args) {
              if (op === 'search') {
                window.catalogCalls.push(args[0])
                return { tracks: [{ id: '988', title: 'Result ' + args[0], artist: 'Example' }] }
              }
              if (op === 'chart') return []
              if (op === 'login') throw Error('Фоновая служба отключена')
              return api.call(op, ...args)
            },
          }
        },
      })
    })
    await p.reload()
    const run = async (term) => {
      const input = p.getByPlaceholder('Поиск музыки')
      await input.fill(term)
      await input.press('Enter')
      await p.locator('.searchOptions').waitFor()
      await p.waitForTimeout(280)
    }
    const radio = (name) => p.getByRole('radio', { name, exact: true })
    const queries = () => p.evaluate(() => window.catalogCalls)
    await p.locator('.homeView').waitFor()
    await p.evaluate(async () => {
      await window.music.call('storageWrite', {
        files: [{ id: 'local-0', file: 'sample', title: 'Sample', artist: 'Test' }],
        settings: { sounds: false, updates: false, autoplay: false, searchSource: 'На устройстве' },
      })
    })
    await p.reload()
    await p.locator('.homeView').waitFor()
    await p.locator('aside').getByRole('radio', { name: 'Поиск', exact: true }).click()
    assert.equal(await radio('На устройстве').count(), 0)
    await run('Sample')
    assert.equal(await radio('Яндекс').count(), 0)
    assert.deepEqual(await queries(), ['Sample'])
    const rows = p.locator('main .track')
    await rows.nth(1).waitFor()
    assert.deepEqual(await rows.evaluateAll((items) => items.map((item) => item.dataset.track)), ['local-0', '988'])
    await p.getByRole('button', { name: 'Настройки', exact: true }).click()
    await p.getByRole('button', { name: 'Войти по коду' }).click()
    await p.locator('dialog').getByRole('button', { name: 'Новый код' }).waitFor()
    console.log('PASS unified search after a profile upgrade and login failure recovery')
  },
  { exe: process.env.TEST_EXE },
)
