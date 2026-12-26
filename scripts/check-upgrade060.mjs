import { launch } from './host-test.mjs'
import { silentWave } from './fixture.mjs'
import { mkdirSync, writeFileSync, readFileSync, existsSync } from 'node:fs'
import { join, resolve } from 'node:path'
import assert from 'node:assert/strict'

mkdirSync('.cache/qa060', { recursive: true })
for (const v of ['0.5.1', '0.5.0']) {
  const opts = { profile: 'transfer-' + v + '-' + Date.now(), defaultDir: true }
  const dir = resolve('.cache/v05/qa-' + opts.profile, 'nosociety-music/profile/v5')
  mkdirSync(dir, { recursive: true })
  const file = join(dir, 'silence.wav'),
    sql = join(dir, 'library.sqlite3')
  writeFileSync(file, silentWave(120))
  const bindings = JSON.stringify({ clip: file })
  writeFileSync(join(dir, 'files.json'), bindings)
  const a = { id: 'local-a', file: 'clip', title: 'Тест A', artist: 'Fixture', seconds: 120 }
  const b = { ...a, id: 'local-b', title: 'Тест B' }
  const old = {
    settings: { originals: false, updates: false, resume: true },
    files: [a],
    history: [{ ...a, at: 1 }],
    likes: [b],
    lists: [{ kind: 'list', title: 'Избранное', id: 'ab', tracks: [a, b, a] }],
    volume: 0.21,
    queue: [a, b, a],
    position: 2,
    resume: { id: a.id, time: 80 },
  }
  const exe =
    v === '0.5.1'
      ? process.env.V051_EXE || 'release/tauri-x64/nosociety.exe'
      : process.env.OLD_EXE || 'release/nosociety-0.5.0-Portable.exe'
  await launch(
    async (p) => {
      assert.equal(await p.evaluate(() => window.__TAURI__.app.getVersion()), v)
      if (v === '0.5.1') {
        await p.evaluate((state) => window.music.call('storageWrite', state), old)
        await p.reload()
        await p.waitForSelector('main')
      } else
        await p.evaluate((state) => {
          for (const [k, val] of Object.entries(state)) localStorage.setItem(k, JSON.stringify(val))
        }, old)
    },
    { ...opts, exe },
  )
  const before = existsSync(sql) && readFileSync(sql)
  assert.equal(!!before, v === '0.5.1')
  const next = { ...opts, exe: process.env.TEST_EXE }
  const read = (p) => p.evaluate(() => window.music.call('storageRead'))
  const click = (p, t) => p.getByRole('button', { name: t, exact: true }).click()
  await launch(async (p) => {
    await p.locator('.transfer').waitFor()
    const data = await read(p)
    assert.equal(data.files.length, 1)
    assert.equal(data.history.length, 0)
    assert.equal(data.queue.length, 0)
    await p.waitForTimeout(500)
    await p.screenshot({ path: '.cache/qa060/transfer-' + v + '.png' })
    await click(p, 'Решить позже')
    await p.locator('dialog').waitFor({ state: 'hidden' })
  }, next)
  await launch(async (p) => {
    assert.equal(await p.locator('.transfer').count(), 0)
    await p.locator('.bottom').getByText('Настройки').click()
    await click(p, 'Перенос из nosociety')
    await p.locator('.transfer label').filter({ hasText: 'История' }).locator('input').uncheck()
    await p.locator('.transfer select').selectOption('all')
    await click(p, 'Перенести выбранное')
    await p.locator('.returnRow').waitFor()
    const data = await read(p)
    for (const k of ['files', 'queue', 'position', 'resume', 'likes', 'volume'])
      assert.deepEqual(data[k], old[k], k)
    assert.deepEqual(
      data.lists,
      old.lists.map((l) => ({ ...l, shared: false })),
    )
    assert.deepEqual(data.history, [])
    assert.equal((await p.evaluate(() => window.music.call('profileInfo'))).unowned.length, 0)
    await p.locator('.bottom .profile').click()
    await click(p, 'Перенос')
    await p.locator('.transfer').waitFor()
    assert.equal(await p.locator('.transfer input[type=checkbox]').count(), 1)
    await click(p, 'Перенести выбранное')
    await p.locator('.transfer').waitFor({ state: 'hidden' })
    await p.locator('.returnRow').waitFor()
    assert.deepEqual((await read(p)).history, old.history)
    assert.deepEqual((await p.evaluate(() => window.music.call('profileInfo'))).groups, {})
    if (!before)
      assert.equal(await p.evaluate(() => localStorage.getItem('queue')), JSON.stringify(old.queue))
  }, next)
  assert.deepEqual(existsSync(sql) && readFileSync(sql), before)
  assert.equal(readFileSync(join(dir, 'files.json'), 'utf8'), bindings)
  console.log('PASS', v, '→ noctlume, postpone, selective import, A/B/A at 80s, owner assignment, source intact')
}
