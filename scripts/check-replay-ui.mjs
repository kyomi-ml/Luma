import { launch } from './host-test.mjs'
import { chooseFolder } from './choose-folder070.mjs'
import { join } from 'node:path'
import { readFileSync } from 'node:fs'
import { randomUUID } from 'node:crypto'
import assert from 'node:assert/strict'

const profile = 'replay-' + randomUUID()
await launch(
  async (p, ctx, root, pid) => {
    const action = (name) => p.getByRole('button', { name, exact: true })
    const panel = p.getByRole('dialog', { name: 'Replay' })
    const canvas = panel.locator('canvas[role="img"]')
    // Send an invalid byte through the real native bridge to verify raw IPC without opening a picker.
    const rejection = await p.evaluate(async () => {
      try {
        await window.music.call('exportReplay', new Uint8Array([0]))
      } catch (e) {
        return String(e)
      }
    })
    assert.match(rejection, /Не удалось проверить карточку/)
    await p.addInitScript(() => {
      let bridge
      window.posters = []
      Object.defineProperty(window, 'music', {
        get: () => bridge,
        set(api) {
          bridge = {
            ...api,
            async call(op, ...args) {
              if (op === 'chart') return []
              if (op !== 'exportReplay') return api.call(op, ...args)
              const [bytes] = args
              const img = await createImageBitmap(new Blob([bytes], { type: 'image/png' }))
              window.posters.push([img.width, img.height, ...bytes.slice(0, 8)])
              img.close()
              return window.posters.length > 1 && api.call(op, ...args)
            },
          }
        },
      })
    })
    const year = await p.evaluate(async () => {
      const now = Date.now()
      const year = new Date(now).getFullYear()
      const starts = [now, +new Date(year, 0, 1) - 1, +new Date(year - 1, 0, 1)]
      await window.music.call('storageWrite', {
        journal: starts.map((at) => ({ at, title: 'SECRET', artist: 'HIDDEN' })),
        settings: { originals: false, updates: false, sounds: false },
      })
      return year
    })
    await p.reload()
    await p.locator('.homeView').waitFor()
    if (await action('Решить позже').isVisible()) await action('Решить позже').click()
    await action('Открыть Replay').click()
    await panel.getByLabel('Год Replay').selectOption(String(year - 1))
    await canvas.waitFor()
    const label = await canvas.getAttribute('aria-label')
    assert(label.includes(String(year - 1)) && label.includes('Запуски треков. 2'))
    assert.doesNotMatch(label, /SECRET|HIDDEN/)
    await action('Сохранить PNG').click()
    await panel.getByText('Сохранение отменено').waitFor()
    const target = join(root,'replay.png')
    await Promise.all([chooseFolder(pid, target, true), action('Сохранить PNG').click()])
    await panel.getByText('Карточка сохранена').waitFor()
    const png = readFileSync(target)
    assert.equal(png.readUInt32BE(16), 1080)
    assert.equal(png.readUInt32BE(20), 1350)
    const expected = [1080, 1350, 137, 80, 78, 71, 13, 10, 26, 10]
    assert.deepEqual(await p.evaluate(() => window.posters), [expected, expected])
    await p.keyboard.press('Escape')
    await p.getByTitle('Статистика', { exact: true }).first().click()
    await p.getByLabel('Год статистики').selectOption(String(year - 1))
    await action('Открыть Replay').click()
    assert.equal(await panel.getByLabel('Год Replay').inputValue(), String(year - 1))
    await p.keyboard.press('Escape')
    const current = p.locator('.listeningDays [aria-current=date]')
    await current.click()
    await action('Открыть Replay').click()
    await canvas.waitFor()
    assert.equal(await panel.getByLabel('Период Replay').inputValue(), 'Дата')
    assert((await canvas.getAttribute('aria-label')).includes('Запуски треков. 1'))
    await p.keyboard.press('Escape')
    const empty = p.locator('.listeningDays button:not(:disabled)').filter({ hasText: '·' })
    if (!(await empty.count())) await action('Предыдущий месяц').click()
    await empty.first().click()
    await action('Открыть Replay').click()
    await panel.getByText(/в журнале нет запусков/).waitFor()
    assert.equal(await action('Сохранить PNG').count(), 0)
    console.log(
      'PASS Replay navigation, year and day, native rejection, PNG pixels with native save and simulated cancellation',
    )
  },
  { profile, exe: process.env.TEST_EXE },
)
