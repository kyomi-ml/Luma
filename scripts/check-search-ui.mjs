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
                return { tracks: [] }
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
    await run('public')
    await radio('На устройстве').click()
    await run('local')
    assert.deepEqual(await queries(), ['public'], 'Local queries must stay on the device')
    await p.waitForFunction(
      async () => (await window.music.call('storageRead')).settings?.searchSource === 'На устройстве',
    )
    await p.reload()
    await p.locator('.homeView').waitFor()
    await p.locator('aside').getByRole('radio', { name: 'Поиск', exact: true }).click()
    assert.equal(await radio('На устройстве').getAttribute('aria-checked'), 'true')
    await run('second')
    assert.deepEqual(await queries(), [])
    await radio('Яндекс').click()
    await p.waitForFunction(() => window.catalogCalls.length === 1)
    assert.deepEqual(await queries(), ['second'])
    await p.getByRole('button', { name: 'Настройки', exact: true }).click()
    await p.getByRole('button', { name: 'Войти по коду' }).click()
    await p.locator('dialog').getByRole('button', { name: 'Новый код' }).waitFor()
    console.log('PASS local search, persistence, explicit online search and login failure recovery')
  },
  { exe: process.env.TEST_EXE },
)
