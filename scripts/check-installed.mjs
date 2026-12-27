import { launch, waitForHost } from './host-test.mjs'
import assert from 'node:assert/strict'

// Called by the disposable Windows runner. The same synthetic profile is
// reopened after update and repair. Keep login credentials out of CI.
const [exe, version, profile, phase] = process.argv.slice(2)
assert.match(profile, /^installer-[a-f0-9]{32}$/)
assert(['first', 'upgrade', 'restart'].includes(phase))
await launch(
  async (page) => {
    await page.locator('.homeView').waitFor({ timeout: 45000 })
    assert.equal(await page.evaluate(() => window.__TAURI__.app.getVersion()), version)
    assert.equal(await page.evaluate(() => window.music.call('account')), null)
    if (phase === 'first') {
      await page.locator('.customButton').click()
      await page.getByTitle('Скрыть · Моя волна').click()
      await page.locator('.customize').getByText('Готово').click()
    } else {
      assert.equal(await page.locator('.hero').count(), 0)
    }
    await waitForHost(page, async () =>
      (await window.music.call('storageRead')).homeLayout?.hidden.includes('wave'),
    )
    await page.getByRole('button', { name: 'Сменить профиль', exact: true }).click()
    await page.getByRole('dialog').getByRole('button', { name: 'Войти через Яндекс', exact: true }).waitFor()
    console.log('PASS installed application', phase, version, 'guest profile, home layout, login entry')
  },
  { exe, profile, defaultDir: true, packaged: true },
)
