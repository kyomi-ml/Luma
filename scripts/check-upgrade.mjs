import { launch } from './host-test.mjs'
import { resolve, join } from 'node:path'
import { readFileSync, writeFileSync, mkdirSync, existsSync } from 'node:fs'
import assert from 'node:assert/strict'
const profile = 'upgrade-' + Date.now()
const dir = resolve('.cache/v05/qa-' + profile, 'nosociety-music/profile/v5')
mkdirSync(dir, { recursive: true })
const clip = join(dir, 'silence.wav')
const wav = Buffer.alloc(16044)
Buffer.from('52494646a43e000057415645666d74201000000001000100401f0000803e00000200100064617461803e0000', 'hex').copy(wav)
writeFileSync(clip, wav)
const fileMap = JSON.stringify({ clip })
writeFileSync(join(dir, 'files.json'), fileMap)
const a = { id: 'local-clip', file: 'clip', title: 'Тест А', artist: 'Test', seconds: 120 }
const b = { ...a, id: 'local-other', title: 'Тест Б' }
const old = {
  settings: { rate: 1, volume: 0, originals: false, updates: false, motion: false, privateMode: false },
  files: [a, b],
  queue: [a, b, a],
  position: 2,
  resume: { id: a.id, time: 80 },
  folders: ['Тест'],
  lists: [{ kind: 'list', title: 'Копия', folder: 'Тест', id: 'p', tracks: [b, a, b] }],
  likes: [a],
  history: [{ ...a, at: 1 }],
  journal: [{ title: a.title, artist: a.artist, at: 1 }],
  counts: { played: 1, replaced: 0, failed: 0 },
  volume: 0,
  shuffle: false,
}
const opts = { profile, defaultDir: true }
const oldExe = process.env.OLD_EXE || 'release/nosociety-0.5.0-Portable.exe'
const exe = process.env.V051_EXE || 'release/nosociety-0.5.1-Portable.exe'
await launch(
  async (p) => {
    assert.equal(await p.evaluate(() => window.__TAURI__.app.getVersion()), '0.5.0')
    await p.evaluate((state) => {
      for (const [k, v] of Object.entries(state)) localStorage.setItem(k, JSON.stringify(v))
    }, old)
  },
  { ...opts, exe: oldExe },
)
assert(!existsSync(join(dir, 'library.sqlite3')))
await launch(
  async (p) => {
    assert.equal(await p.evaluate(() => window.__TAURI__.app.getVersion()), '0.5.1')
    const result = await p.evaluate(() => window.music.call('storageRead'))
    for (const [key, val] of Object.entries(old)) assert.deepEqual(result[key], val, key)
    assert.equal(readFileSync(join(dir, 'files.json'), 'utf8'), fileMap)
    assert(existsSync(join(dir, 'library-import.sqlite3')))
    assert.equal(
      await p.evaluate(async () => {
        const response = await fetch(await window.music.call('fileUrl', 'clip'))
        return response.ok && (await response.arrayBuffer()).byteLength > 0
      }),
      true,
    )
    await p.evaluate(async () => {
      await window.music.call('storageWrite', {
        volume: 0.25,
        settings: { updates: false, privateMode: true },
      })
      localStorage.volume = '0.8'
    })
  },
  { ...opts, exe },
)
await launch(
  async (p) => {
    const result = await p.evaluate(() => window.music.call('storageRead'))
    assert.equal(result.volume, 0.25)
    assert.deepEqual(result.queue, old.queue)
    assert.deepEqual(result.resume, old.resume)
    assert.equal(result.position, 2)
    assert(result.settings.privateMode)
    await p.getByText('Мои файлы', { exact: true }).first().click()
    await p.locator('.track .artButton').nth(1).click()
    await p.waitForTimeout(1000)
    const after = await p.evaluate(() => window.music.call('storageRead'))
    for (const key of ['queue', 'position', 'resume', 'history', 'journal', 'counts'])
      assert.deepEqual(after[key], old[key], key)
    console.log(
      'PASS upgrade 0.5.0 to 0.5.1, files, repeated A/B/A at 80s, history, private mode, no reimport',
    )
  },
  { ...opts, exe },
)
