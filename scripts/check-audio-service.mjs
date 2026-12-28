// Exercise a bundled service in a new empty profile. No device, account or
// network is needed. Only the ephemeral loopback API is contacted.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { randomUUID } from 'node:crypto'
import { mkdir, mkdtemp, readFile, readdir, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { createInterface } from 'node:readline'
import { build } from 'esbuild'

const dir = await mkdtemp(join(tmpdir(), 'noctlume-audio-'))
const output = join(dir, 'service.cjs')
let child, done
try {
  const bundle = await build({
    entryPoints: ['desktop/service.mjs'],
    platform: 'node',
    format: 'cjs',
    outfile: output,
    bundle: true,
    metafile: true,
    plugins: [{
      name: 'isolated-service',
      setup(api) {
        api.onResolve({ filter: /^\.\/dpapi\.node$/ }, (args) => ({ path: args.path, namespace: 'stub' }))
        api.onLoad({ filter: /.*/, namespace: 'stub' }, () => ({ contents: 'module.exports = {}' }))
      },
    }],
    banner: { js: "globalThis.fetch = () => { throw Error('External requests disabled') }" },
  })
  assert(!Object.keys(bundle.metafile.inputs).some(path => /onnxruntime|@huggingface/.test(path)))
  const profile = join(dir, 'nosociety-music', 'profile', 'v5')
  await mkdir(profile, { recursive: true })
  child = spawn(process.execPath, [output, profile], {
    env: { ...process.env, LOCALAPPDATA: dir },
    windowsHide: true, timeout: 20000, stdio: ['pipe', 'pipe', 'inherit'],
  })
  done = once(child, 'close')
  const rows = createInterface({ input: child.stdout })[Symbol.asyncIterator]()
  let id = 0
  async function request(name, ...args) {
    child.stdin.write(JSON.stringify({ id: ++id, name, args }) + '\n')
    for (;;) {
      const row = await rows.next()
      assert(!row.done, 'Audio service terminated')
      const answer = JSON.parse(row.value)
      if (answer.id === id) return answer
    }
  }
  const base = (await request('init')).value
  assert.match(base, /^http:\/\/127\.0\.0\.1:\d+\/[a-f0-9-]+\/$/)
  assert.equal((await request('account')).value, null)
  for (const name of ['modelsList', 'modelInstall', 'modelCancel', 'modelRemove', 'cancelAI', 'infer']) {
    assert.equal((await request(name)).error, 'Нет команды')
  }
  async function post(name, bytes, endpoint = base) {
    const reply = await fetch(endpoint + name, {
      method: 'POST', body: new Uint8Array(bytes), signal: AbortSignal.timeout(3000), redirect: 'error',
    })
    await reply.body?.cancel()
    return reply.status
  }
  assert.equal(await post('split', 8192), 405)
  assert.equal(await post('pcm/idle', 16), 400)
  // Correct size, no exclusive audio session. Never send samples to a device.
  assert.equal(await post('pcm/idle', 8192), 429)
  // The actual bundled sidecar must not share the stream/PCM endpoint with
  // OBS, retain a retired address, or forward private fields to the overlay.
  const session = randomUUID()
  const now = {
    status: 'playing', title: 'Fixture', artist: 'Synthetic', duration: 180, position: 13,
    file: 'private-file', titleFromFile: false, mediaKey: 'opaque', album: 'private-album',
  }
  assert.equal((await request('obsUpdate', session, 0, now)).value, false)
  const source = (await request('obsStart', session)).value
  assert(/^http:\/\/127\.0\.0\.1:\d+\/[A-Za-z0-9_-]{43}\/$/.test(source.url))
  assert.notEqual(new URL(source.url).origin, new URL(base).origin)
  assert.equal(source.json, source.url + 'now.json')
  async function snapshot() {
    const reply = await fetch(source.json, { redirect: 'error', signal: AbortSignal.timeout(2500) })
    assert.equal(reply.status, 200)
    assert.equal(reply.headers.get('cache-control'), 'no-store')
    return reply.json()
  }
  assert.deepEqual(await snapshot(), { status: 'stopped' })
  assert.equal((await request('obsUpdate', session, 1, now)).value, true)
  const visible = await snapshot()
  assert.deepEqual(Object.keys(visible).sort(), ['artist', 'duration', 'position', 'status', 'title'])
  assert.equal(visible.title, now.title)
  assert.equal(visible.artist, now.artist)
  assert.equal(visible.status, 'playing')
  assert.equal(await post('now.json', 0, source.url), 405)
  assert.equal((await request('obsUpdate', session, 3, null)).value, true)
  await request('obsUpdate', session, 2, now)
  assert.deepEqual(await snapshot(), { status: 'stopped' })
  assert.equal((await request('obsStop', session)).value, true)
  assert.equal((await request('obsUpdate', session, 4, now)).value, false)
  await assert.rejects(snapshot(), /fetch failed/)
  const second = (await request('obsStart', randomUUID())).value
  assert.notEqual(new URL(second.url).pathname, new URL(source.url).pathname)
  assert.equal((await request('obsStop')).value, true)
  console.log('PASS isolated OBS IPC, independent local source, ordered updates, revocation and address rotation')
  const folder = join(dir, 'Luma')
  const frame = { ...now, album: '', rate: 1, line: 'Fixture line' }
  assert.deepEqual((await request('widgetNow', frame)).value, { folder })
  assert.equal(await readFile(join(folder, 'lyrics.txt'), 'utf8'), frame.line)
  await request('widgetNow', null)
  assert.deepEqual(await readdir(folder), [])
  assert.deepEqual((await request('widgetNow', frame)).value, { folder })
  child.stdin.end()
  assert.equal((await done)[0], 0)
  assert.deepEqual(await readdir(folder), [])
  console.log('PASS isolated widget IPC, revocation and service close')
  console.log('PASS audio service, retained PCM endpoint and retired worker commands')
} finally {
  if (child?.exitCode === null && !child.signalCode) child.kill()
  await done
  await rm(dir, { recursive: true, force: true, maxRetries: 3 })
}
