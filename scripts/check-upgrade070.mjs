import manifest from '../package.json' with { type: 'json' }
// Real pre-1.0 Portable data is created under an isolated local profile.
import { launch } from './host-test.mjs'
import { silentWave } from './fixture.mjs'
import { chooseFolder } from './choose-folder070.mjs'
import { mkdirSync, writeFileSync, renameSync, realpathSync } from 'node:fs'
import { resolve, join, sep } from 'node:path'
import { randomUUID } from 'node:crypto'
import assert from 'node:assert/strict'

const previous = process.env.FROM_VERSION || '0.7.0'
assert(['0.6.0', '0.7.0', '1.0.0', '1.0.1', '1.1.0', '1.2.0', '1.7.0', '2.0.0'].includes(previous))
const profile = 'upgrade070-' + randomUUID()
const root = resolve('.cache/v05/qa-' + profile)
const v5 = join(root, 'nosociety-music/profile/v5')
const old = join(root, 'Прежде')
const next = join(root, 'Теперь')
mkdirSync(v5, { recursive: true })
mkdirSync(old)
mkdirSync('.cache/qa070', { recursive: true })
const file = join(old, 'Старая запись.wav')
writeFileSync(file, silentWave(120))
writeFileSync(join(v5, 'files.json'), JSON.stringify({ old: file }))
const a = { id: 'local-old', file: 'old', title: 'Старая запись', artist: 'Локальный файл', seconds: 120 }
const state = {
  settings: { originals: false, updates: false, resume: true },
  files: [a],
  history: [{ ...a, at: 1 }],
  likes: [a],
  lists: [{ id: 'p', title: 'До обновления', kind: 'list', tracks: [a, a] }],
  queue: [a, a],
  position: 1,
  resume: { id: a.id, time: 80 },
  homeLayout: { hidden: ['repeat'], order: ['wave'], start: 'home' },
}
const call = (p, ...args) => p.evaluate((args) => window.music.call(...args), args)
const check = async (p) => {
  const data = await call(p, 'storageRead')
  for (const name of ['queue', 'position', 'resume', 'likes', 'lists', 'homeLayout', 'history'])
    assert.deepEqual(data[name], state[name], name)
  assert.equal(data.files.length, 1)
  assert.equal(data.files[0].file, 'old')
}
await launch(
  async (p) => {
    assert.equal(await p.evaluate(() => window.__TAURI__.app.getVersion()), previous)
    await call(p, 'importSelected', { groups: [], files: true })
    await call(p, 'storageWrite', state)
    await p.reload()
    await p.waitForSelector('main', { timeout: 30000 })
    await check(p)
  },
  { profile, exe: 'release/noctlume-' + previous + '-Portable.exe' },
)
assert(realpathSync(old).startsWith(realpathSync(root) + sep) && next.startsWith(root + sep))
renameSync(old, next)
await launch(
  async (p, context, root, pid) => {
    assert.equal(await p.evaluate(() => window.__TAURI__.app.getVersion()), manifest.version)
    await check(p)
    assert.equal(await p.locator('.transfer').count(), 0)
    await p.locator('aside').getByRole('radio', { name: 'Мои файлы', exact: true }).click()
    await Promise.all([
      chooseFolder(pid, next),
      p.getByRole('button', { name: 'Найти перемещённые' }).click(),
    ])
    const checkbox = p.locator('.scanMatch input')
    await checkbox.waitFor({ timeout: 30000 })
    const apply = p.getByRole('button', { name: /Обновить пути/ })
    assert.equal(await checkbox.isChecked(), false)
    assert.equal(await apply.isEnabled(), false)
    await p.locator('.toast').waitFor({ state: 'hidden', timeout: 8500 })
    await p.mouse.move(640, 65)
    await p.waitForTimeout(500)
    await p.screenshot({ path: '.cache/qa070/legacy.png' })
    await checkbox.check()
    await apply.click()
    await p.locator('.scanCard').waitFor({ state: 'hidden', timeout: 20000 })
    await check(p)
    assert.match((await call(p, 'storageRead')).files[0].digest, /^[a-f0-9]{64}$/)
    assert(
      await p.evaluate(async () => {
        const r = await fetch(await window.music.call('fileUrl', 'old'), { headers: { Range: 'bytes=0-3' } })
        return r.status === 206 && (await r.text()) === 'RIFF'
      }),
    )
    console.log(
      'PASS ' +
        previous +
        ' Portable to ' + manifest.version + ', preserved layout, old ID and second queue occurrence at 80s, legacy name-only opt-in',
    )
  },
  { profile, exe: process.env.TEST_EXE },
)
