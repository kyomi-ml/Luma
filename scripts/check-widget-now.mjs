import assert from 'node:assert/strict'
import { access, link, mkdir, mkdtemp, readFile, readdir, rm, symlink, unlink, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as wait } from 'node:timers/promises'
import { widgetFiles } from '../desktop/widgetNow.mjs'

const root = await mkdtemp(join(tmpdir(), 'luma-widget-'))
const profile = join(root, 'nosociety-music', 'profile', 'v5')
const folder = join(root, 'Luma')
const song = join(folder, 'now-playing.txt')
const lyrics = join(folder, 'lyrics.txt')
const data = join(folder, 'now-playing.json')
const read = (file) => readFile(file, 'utf8')
const current = async () => JSON.parse(await read(data))
const frame = {
  status: 'playing', title: 'Тест', artist: 'Example', album: 'Fixture',
  position: 13.5, duration: 80, rate: 1.25, line: 'Проверка?',
}
let widgets
try {
  await mkdir(profile, { recursive: true })
  widgets = widgetFiles(profile, root)
  await widgets.update(null)
  await assert.rejects(access(folder), { code: 'ENOENT' })
  const before = Date.now()
  assert.deepEqual(await widgets.update({
    ...frame, updatedAt: 0, player: 'spoof', version: 123,
    mediaKey: 'opaque', stream: 'https://private.invalid/', id: 'secret',
  }), { folder })
  const { updatedAt, ...published } = await current()
  assert(updatedAt >= before && updatedAt <= Date.now())
  assert.deepEqual(published, { version: 1, player: 'Luma', ...frame })
  assert.equal(await read(song), 'Example — Тест')
  assert.equal(await read(lyrics), frame.line)
  await widgets.update({ ...frame, status: 'paused', position: 900 })
  assert.equal((await current()).position, frame.duration)
  assert.equal((await current()).status, 'paused')
  assert.equal((await current()).line, '')
  assert.equal(await read(lyrics), '')
  await widgets.update({ ...frame, line: 'https://private.invalid', artist: 'C:\\private\\test.mp3' })
  assert.equal((await current()).line, '')
  assert.equal(await read(song), frame.title)
  for (const invalid of [
    { status: 'loading' }, { private: true }, { titleFromFile: true },
    { title: 'file:///local.wav' }, { rate: Infinity }, { duration: -1 }, { position: NaN },
  ]) {
    await widgets.update(frame)
    assert.equal(await widgets.update({ ...frame, ...invalid }), null)
    assert.deepEqual(await readdir(folder), [])
  }
  await Promise.all([widgets.update(frame), widgets.update({ ...frame, title: 'Next' }), widgets.update(null)])
  assert.deepEqual(await readdir(folder), [])
  await widgets.update(frame)
  // Neither another profile root nor a junction may redirect output.
  const isolated = widgetFiles(join(root, 'different-profile'), root)
  await assert.rejects(isolated.update(frame))
  await isolated.close()
  assert.equal(await read(lyrics), frame.line)
  // Simulate a crash between staging a new lyric and replacing the old one.
  await widgets.update({ ...frame, line: 'Changed' })
  const marker = join(folder, '.luma-widget-v1.json')
  const { stamp } = JSON.parse(await read(marker))
  await writeFile(lyrics + '.' + stamp + '.tmp', 'Changed')
  await writeFile(lyrics, frame.line)
  const restored = widgetFiles(profile, root)
  await restored.update(null)
  assert.deepEqual(await readdir(folder), [])
  await restored.close()
  await writeFile(song, 'Personal file')
  await assert.rejects(widgets.update(frame))
  await widgets.update(null)
  assert.deepEqual(await readdir(folder), ['now-playing.txt'])
  assert.equal(await read(song), 'Personal file')
  await unlink(song)
  await writeFile(marker, 'unrelated owner')
  await assert.rejects(widgets.update(frame))
  assert.equal(await read(marker), 'unrelated owner')
  await unlink(marker)
  await widgets.update(frame)
  await writeFile(lyrics, 'Changed by another app')
  await assert.rejects(widgets.update({ ...frame, line: 'Next' }))
  assert.deepEqual(await readdir(folder), ['lyrics.txt'])
  assert.equal(await read(lyrics), 'Changed by another app')
  const external = join(root, 'original')
  await link(lyrics, external)
  await assert.rejects(widgets.update(frame))
  await unlink(lyrics)
  await widgets.close()
  await rm(folder, { recursive: true })
  await symlink(profile, folder, 'junction')
  widgets = widgetFiles(profile, root)
  await assert.rejects(widgets.update(frame))
  assert.deepEqual(await readdir(profile), [])
  await widgets.close()
  await unlink(folder)
  widgets = widgetFiles(profile, root, 120)
  await widgets.update(frame)
  for (let i = 0; i < 80 && (await readdir(folder)).length; i++) await wait(25)
  assert.deepEqual(await readdir(folder), [])
  assert.equal(await read(external), 'Changed by another app')
  console.log('PASS local widget contract, privacy, ownership, restart, profile isolation, stale heartbeat')
} finally {
  await widgets?.close().catch(() => {})
  await rm(root, { recursive: true, force: true, maxRetries: 3 })
}
