import { launch } from './host-test.mjs'
import { copyFileSync, existsSync, mkdirSync } from 'node:fs'
import { join } from 'node:path'
import assert from 'node:assert/strict'
import manifest from '../package.json' with { type: 'json' }

const exe = process.env.TEST_EXE || 'release/noctlume-' + manifest.version + '-Portable.exe'
const bundled = /Offline\.exe$/i.test(exe)
const live = process.env.TEST_MODEL_DOWNLOAD === '1' && !bundled
await launch(
  async (p, ctx, root) => {
    const folder = join(root, 'nosociety-music/profile/v5/models-v1')
    const rows = () => p.evaluate(() => window.music.call('modelsList'))
    async function settings() {
      await p.getByText('Настройки', { exact: true }).first().click()
      await p.locator('.prefsNav nav').getByRole('button', { name: 'Хранилище', exact: true }).click()
      await p.locator('.modelKit').nth(1).waitFor()
      assert.equal(await p.locator('.modelKit').count(), 2)
    }
    const resuming = live && !!process.env.TEST_PROFILE
    const check = await rows()
    assert.equal(check.length, 3)
    assert(
      check.every((r) =>
        bundled
          ? r.state === 'ready' && r.source === 'bundled'
          : resuming
            ? ['ready', 'partial', 'missing'].includes(r.state)
            : r.state === 'missing',
      ),
    )
    if (!live || !process.env.TEST_PROFILE) assert(!existsSync(folder))
    await settings()
    const kit = p.locator('.modelKit').nth(1)
    await kit.scrollIntoViewIfNeeded()
    await p.waitForTimeout(500)
    await p.screenshot({ path: '.cache/kit-' + (bundled ? 'offline' : 'portable') + '.png' })
    if (bundled) {
      assert.equal(await p.locator('.modelActions button').count(), 0)
      const protectedItem = await p.evaluate(() => window.music.call('modelRemove', 'htdemucs.onnx'))
      assert.equal(protectedItem.source, 'bundled')
      assert.equal(protectedItem.removable, false)
    } else {
      if (!resuming) assert.equal(await p.getByText('Скачать модель', { exact: true }).count(), 2)
      if (live) {
        const download = kit.getByRole('button', {
          name: /Скачать модель|Продолжить загрузку|Повторить загрузку/,
        })
        for (let attempt = 0; attempt < 4; attempt++) {
          if (await kit.getByText('Готово на этом ПК').isVisible()) break
          await download.click()
          await kit.getByRole('progressbar').waitFor()
          await kit.getByRole('progressbar').waitFor({ state: 'hidden', timeout: 180000 })
          if (await kit.getByText('Готово на этом ПК').isVisible()) break
          await p.waitForTimeout(1000 * (attempt + 1))
        }
      } else {
        mkdirSync(folder, { recursive: true })
        for (const { id } of check.filter((r) => r.id.startsWith('encoder') || r.id.startsWith('decoder')))
          copyFileSync(join('models', id), join(folder, id))
        await p.reload()
        await p.waitForSelector('main')
        await settings()
      }
      await kit.getByText('Готово на этом ПК').waitFor({ timeout: live ? 180000 : 10000 })
    }
    const translated = await p.evaluate(() =>
      window.music.call('infer', 'translate', 'Open the settings window.'),
    )
    assert.match(translated, /[а-яё]{3,}/i)
    if (!bundled) {
      await kit.getByRole('button', { name: 'Удалить модель' }).click()
      assert((await rows()).some((r) => r.removable))
      await kit.getByRole('button', { name: 'Подтвердить удаление' }).click()
      await kit.getByRole('button', { name: 'Скачать модель' }).waitFor()
      assert((await rows()).every((r) => r.state === 'missing'))
    }
    console.log(
      'PASS model manager, actual local translation, ' +
        (bundled
          ? 'protected Offline assets'
          : live
            ? 'GitHub download and removal'
            : 'external files and confirmed removal'),
    )
  },
  { exe, profile: live && /^\d{13}$/.test(process.env.TEST_PROFILE) ? process.env.TEST_PROFILE : undefined },
)
