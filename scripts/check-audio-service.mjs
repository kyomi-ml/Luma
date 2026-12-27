// Exercise a bundled service in a new empty profile. No device, account or
// network is needed. Only the ephemeral loopback API is contacted.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { mkdtemp, rm } from 'node:fs/promises'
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
  child = spawn(process.execPath, [output, dir], { windowsHide: true, timeout: 20000, stdio: ['pipe', 'pipe', 'inherit'] })
  done = once(child, 'close')
  const rows = createInterface({ input: child.stdout })[Symbol.asyncIterator]()
  let id = 0
  async function request(name) {
    child.stdin.write(JSON.stringify({ id: ++id, name, args: [] }) + '\n')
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
  async function post(name, bytes) {
    const reply = await fetch(base + name, {
      method: 'POST', body: new Uint8Array(bytes), signal: AbortSignal.timeout(3000), redirect: 'error',
    })
    await reply.body?.cancel()
    return reply.status
  }
  assert.equal(await post('split', 8192), 405)
  assert.equal(await post('pcm/idle', 16), 400)
  // Correct size, no exclusive audio session. Never send samples to a device.
  assert.equal(await post('pcm/idle', 8192), 429)
  child.stdin.end()
  assert.equal((await done)[0], 0)
  console.log('PASS audio service, retained PCM endpoint and retired worker commands')
} finally {
  if (child?.exitCode === null && !child.signalCode) child.kill()
  await done
  await rm(dir, { recursive: true, force: true, maxRetries: 3 })
}
