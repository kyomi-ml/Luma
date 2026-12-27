import { launch, waitForHost } from './host-test.mjs'
import { silentWave } from './fixture.mjs'
import { join, resolve } from 'node:path'
import { mkdirSync, writeFileSync } from 'node:fs'
import { execFileSync } from 'node:child_process'
import assert from 'node:assert/strict'

const profile = 'resume-' + Date.now()
const opts = { profile, exe: process.env.TEST_EXE, defaultDir: true }
const dir = resolve('.cache/v05/qa-' + profile, 'nosociety-music/profile/v5')
mkdirSync(dir, { recursive: true })
const file = join(dir, 'silence.wav')
writeFileSync(file, silentWave(120))
writeFileSync(join(dir, 'files.json'), JSON.stringify({ clip: file }))
const a = { id: 'local-a', file: 'clip', title: 'Тест A', artist: 'Fixture', seconds: 120 }
const b = { ...a, id: 'local-b', title: 'Тест B' }
const start = async (p) => {
  await p.locator('.mainPlay[aria-label="Играть"]').click()
  await p.waitForSelector('.mainPlay[aria-label="Пауза"]')
  await p.waitForFunction(() => !document.querySelector('[aria-label="Позиция"]').disabled)
}
let stopped
await launch(async (p) => {
  await p.evaluate(
    ([a, b]) =>
      window.music.call('storageWrite', {
        queue: [a, b, a],
        position: 2,
        resume: null,
        settings: { resume: true, originals: false, updates: false, motion: false },
      }),
    [a, b],
  )
  await p.reload()
  await start(p)
  await p.locator('input[aria-label="Позиция"]').fill('80')
  await p.waitForFunction(() => Number(document.querySelector('[aria-label="Позиция"]').value) > 80)
  await p.locator('.mainPlay').click()
  await p.waitForSelector('.mainPlay[aria-label="Играть"]')
  await waitForHost(p, async () => (await window.music.call('storageRead')).resume?.time >= 80)
  stopped = (await p.evaluate(() => window.music.call('storageRead'))).resume.time
  assert(stopped < 85)
}, opts)
await launch(async (p) => {
  const data = await p.evaluate(() => window.music.call('storageRead'))
  assert.equal(data.position, 2)
  assert.deepEqual(data.queue, [a, b, a])
  assert(Math.abs(data.resume.time - stopped) < 0.2)
  await start(p)
  await p.waitForFunction((t) => Number(document.querySelector('[aria-label="Позиция"]').value) > t, stopped)
  await p.locator('.mainPlay').click()
  const after = await p.locator('input[aria-label="Позиция"]').inputValue()
  assert(Number(after) < stopped + 5)
  console.log('PASS audio pause and process restart on second A', { stopped, after })
}, opts)
const db = join(dir, '../v6/profile-1.sqlite3')
const [plays, ms] = execFileSync(
  'python',
  [
    '-c',
    "import sqlite3,sys,pathlib; c=sqlite3.connect(pathlib.Path(sys.argv[1]).as_uri()+'?mode=ro',uri=True); print(*c.execute('select count(distinct event_id),sum(played_ms) from listen_intervals').fetchone())",
    db,
  ],
  { encoding: 'utf8' },
)
  .trim()
  .split(' ')
  .map(Number)
assert(plays === 2 && ms > 0 && ms < 10000)
console.log('PASS two starts, seek excluded', { plays, ms })
