import { launch, waitForHost } from './host-test.mjs'
import { resolve, join } from 'node:path'
import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { createHash } from 'node:crypto'
import assert from 'node:assert/strict'
const version = JSON.parse(readFileSync('package.json')).version
const opts = {
  profile: 'portable-' + Date.now(),
  exe: resolve(process.env.TEST_EXE || 'release/noctlume-' + version + '-Portable.exe'),
  defaultDir: true,
}
const digest = (path) => createHash('sha256').update(readFileSync(path)).digest('hex')
for (const pass of [0, 1])
  await launch(async (p, ctx, root) => {
    const data = join(root, 'nosociety-music')
    const dirs = readdirSync(join(data, 'runtime'))
    assert.equal(dirs.length, 1)
    assert(dirs[0].startsWith(version + '-'))
    assert(!existsSync(join(data, 'profile/v5/session.bin')))
    assert(existsSync(join(data, 'profile/v5/web')))
    assert(existsSync(join(data, 'profile/v6/device.sqlite3')))
    assert(existsSync(join(data, 'profile/v6/profile-1.sqlite3')))
    assert.equal(await p.title(), 'noctlume')
    await p.locator('.homeView').waitFor()
    assert.equal(await p.evaluate(() => window.music.call('account')), null)
    assert.equal(await p.evaluate(() => window.__TAURI__.app.getVersion()), version)
    assert.equal(await p.evaluate(() => localStorage.getItem('portable-check')), pass ? 'ok' : null)
    if (!pass) {
      for (const f of [
        'noctlume.exe',
        'node.exe',
        'noctlume-output.exe',
        'service.cjs',
        'infer.cjs',
        'dpapi.node',
      ]) {
        assert.equal(digest(join(data, 'runtime', dirs[0], f)), digest(join('release/noctlume-x64', f)))
      }
      const sounds = readdirSync('public/sounds')
      const decoded = await p.evaluate(async (names) => {
        const ac = new OfflineAudioContext(1, 1, 16000)
        for (const name of names) {
          const r = await fetch('/sounds/' + name)
          if (!r.ok || !(await ac.decodeAudioData(await r.arrayBuffer())).length) return false
        }
        localStorage.setItem('portable-check', 'ok')
        return true
      }, sounds)
      assert(decoded)
      await p.locator('.customButton').click()
      await p.getByTitle('Скрыть · Моя волна').click()
      await p.locator('.customize').getByText('Готово').click()
      await waitForHost(p, async () =>
        (await window.music.call('storageRead')).homeLayout?.hidden.includes('wave'),
      )
      console.log('PASS portable', version, 'clean profile, files and', sounds.length, 'sounds')
    } else {
      assert.equal(await p.locator('.hero').count(), 0)
      await p.locator('.customButton').click()
      await p.getByTitle('Сбросить раскладку').click()
      await p.locator('.customize').getByText('Готово').click()
      await p.locator('.hero').waitFor()
      console.log('PASS portable restart, layout preserved, reset, profile restored, runtime reused')
    }
  }, opts)
