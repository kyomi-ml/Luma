import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { existsSync } from 'node:fs'
import { link, mkdir, mkdtemp, readFile, realpath, rm, stat, symlink, unlink, writeFile } from 'node:fs/promises'
import { Socket } from 'node:net'
import { basename, dirname, join } from 'node:path'
import { setTimeout as wait } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'

// Keep production pins immutable. Load an in-memory copy with tiny synthetic weights for transfer tests.
Socket.prototype.connect = () => assert.fail('Unexpected network connection')
const directory = dirname(fileURLToPath(import.meta.url))
const script = new URL('../desktop/models.mjs', import.meta.url)
const source = await readFile(script, 'utf8')
const restore = new URL('./restore-models.py', import.meta.url)
const pins = existsSync(restore) ? await readFile(restore, 'utf8') : null
const names = ['encoder_model_quantized.onnx', 'decoder_model_quantized.onnx', 'htdemucs.onnx']
const [id, other, last] = names
const payload = Buffer.alloc(360000, 61)
const sha = createHash('sha256').update(payload).digest('hex')
const matches = []
const fixture = source.replace(/'([\w]+\.onnx)':\s*\[(\d+),\s*'([0-9a-f]{64})'\]/g, (_, name, size, hash) => {
  matches.push(name)
  if (pins) assert(pins.includes('"' + name + '": (' + size + ', "' + hash + '")'), name)
  return "'" + name + "': [" + payload.length + ", '" + sha + "']"
})
assert.deepEqual(matches, names)
const base = 'https://github.com/kyomi-ml/noctlume/releases/download/v1.1.0/'
const asset = 'https://release-assets.githubusercontent.com/github-production-release-asset/42/synthetic?key=private'
const calls = []
let respond
globalThis.fetch = async (input, options) => {
  const url = String(input)
  calls.push({ url, range: options.headers.Range })
  assert.equal(options.redirect, 'manual')
  assert.equal(options.credentials, 'omit')
  assert.equal(options.headers['Accept-Encoding'], 'identity')
  return respond(url, options)
}
const { createModels, resolveModel } = await import(
  'data:text/javascript;base64,' + Buffer.from(fixture).toString('base64')
)
const home = await mkdtemp(join(directory, 'models-test-'))
const root = join(home, 'app'),
  data = join(home, 'profile')
const embedded = join(root, 'models'),
  local = join(data, 'models-v1')
const target = join(local, id),
  part = target + '.part'
const events = []
const options = {
  root,
  data,
  send(event, item) {
    assert.equal(event, 'model')
    assert(!JSON.stringify(item).includes('private'))
    assert(!JSON.stringify(item).includes('https:'))
    events.push(item)
  },
}
let models = createModels(options)
async function until(test) {
  for (let i = 0; i < 300; i++) {
    if (await test()) return
    await wait(10)
  }
  assert.fail('Timed out waiting for model state')
}
function start(mode, model = id) {
  events.length = 0
  calls.length = 0
  respond = mode
  assert.equal(models.install(model), true)
  assert.equal(models.install(model), false)
}
async function done(state) {
  await until(() => !['verifying', 'downloading'].includes(events.at(-1)?.state))
  const item = events.at(-1)
  assert.equal(item.state, state, item.error)
  return item
}
const redirect = (location) => new Response(null, { status: 302, headers: { location } })
try {
  await mkdir(embedded, { recursive: true })
  await mkdir(data)
  const initial = await models.list()
  assert.deepEqual(
    initial.map((m) => m.id),
    names,
  )
  assert(initial.every((m) => m.state === 'missing' && !m.removable))
  assert(!existsSync(local))
  await assert.rejects(resolveModel(options, id))
  for (const bad of [
    '../' + id,
    '..\\' + id,
    id + ':alt',
    id + '\0',
    'constructor',
    '__proto__',
    base + id,
    [id],
    { id },
  ]) {
    assert.throws(() => models.install(bad))
    assert.throws(() => models.cancel(bad))
    await assert.rejects(models.remove(bad))
    await assert.rejects(resolveModel(options, bad))
  }
  assert.equal(calls.length, 0)
  for (const url of ['https://example.test/other', 'http://github.com/x', asset.replace('https://', 'https://user@')]) {
    start(() => redirect(url))
    await done('error')
    assert.deepEqual(calls, [{ url: base + id, range: undefined }])
    assert(!existsSync(target))
  }

  let attempts = 0
  start(() => {
    if (++attempts === 1) throw new TypeError('fetch failed', {cause:{code:'ECONNRESET'}})
    return new Response(payload)
  })
  await done('ready')
  assert.equal(attempts, 2)
  await models.remove(id)
  // A truncated response never becomes the active model. The next process can resume it.
  const offset = 81000
  start(() => new Response(payload.subarray(0, offset)))
  assert.equal((await done('error')).bytes, offset)
  assert(!existsSync(target))
  await assert.rejects(resolveModel(options, id))
  models.close()
  models = createModels(options)
  assert.equal((await models.list())[0].state, 'partial')
  start(() => new Response(payload, { status: 206, headers: { 'Content-Range': 'bytes 1-3/10' } }))
  await done('error')
  assert.equal((await stat(part)).size, offset)
  start((url) =>
    url === base + id
      ? redirect(asset)
      : new Response(payload.subarray(offset), {
          status: 206,
          headers: {
            'Content-Length': String(payload.length - offset),
            'Content-Range': 'bytes ' + offset + '-' + (payload.length - 1) + '/' + payload.length,
          },
        }),
  )
  assert.equal((await done('ready')).source, 'external')
  assert.deepEqual(
    calls,
    [base + id, asset].map((url) => ({ url, range: 'bytes=' + offset + '-' })),
  )
  assert.equal(await resolveModel(options, id), target)
  assert(!existsSync(part))
  assert((await readFile(target)).equals(payload))
  start(() => assert.fail('Already installed'))
  await done('ready')
  assert.equal(calls.length, 0)

  // Verify content, including same-sized corruption and excess payloads without a Content-Length.
  const wrong = Buffer.alloc(payload.length, 91)
  await writeFile(target, wrong)
  assert.equal((await models.list())[0].state, 'error')
  await assert.rejects(resolveModel(options, id))
  start(() => new Response(wrong))
  assert.match((await done('error')).error, /SHA-256/)
  assert((await readFile(target)).equals(wrong))
  start(() => new Response(Buffer.alloc(payload.length + 1)))
  await done('error')
  assert((await readFile(target)).equals(wrong))
  start(() => new Response(payload, { headers: { 'Content-Length': '1' } }))
  await done('error')
  assert((await readFile(target)).equals(wrong))
  start(() => new Response(payload))
  await done('ready')
  assert.equal(await resolveModel(options, id), target)

  await writeFile(join(embedded, id), payload)
  await writeFile(join(local, other), payload)
  await writeFile(join(local, 'notes.txt'), 'unchanged')
  assert.equal((await models.list())[0].source, 'bundled')
  assert.equal(await resolveModel(options, id), join(embedded, id))
  const kept = await models.remove(id)
  assert.equal(kept.source, 'bundled')
  assert.equal(kept.removable, false)
  assert(!existsSync(target))
  assert(existsSync(join(embedded, id)))
  assert(existsSync(join(local, other)))
  assert.equal(await readFile(join(local, 'notes.txt'), 'utf8'), 'unchanged')
  await unlink(join(embedded, id))

  // Cancelling in the middle preserves the prefix. A server ignoring Range must restart at byte zero.
  start(
    (url, { signal }) =>
      new Response(
        new ReadableStream({
          start(stream) {
            stream.enqueue(payload.subarray(0, offset))
            signal.addEventListener('abort', () => stream.error(signal.reason), { once: true })
          },
        }),
      ),
  )
  await until(async () => existsSync(part) && (await stat(part)).size === offset)
  await assert.rejects(models.remove(id))
  assert(models.cancel(id))
  assert(!models.cancel(id))
  assert.equal((await done('partial')).bytes, offset)
  start(() => new Response(payload))
  await done('ready')
  assert.equal(calls[0].range, 'bytes=' + offset + '-')
  assert((await readFile(target)).equals(payload))
  await models.remove(id)

  // Interrupted atomic publish: a verified, complete part needs no download.
  await writeFile(part, payload)
  start(() => assert.fail('Completed part should not require a request'))
  await done('ready')
  assert.equal(calls.length, 0)
  await models.remove(id)
  await link(join(local, other), part)
  await assert.rejects(models.remove(id))
  start(() => assert.fail('Unexpected request for hard link'))
  await done('error')
  assert.equal(calls.length, 0)
  await unlink(part)
  const linked = join(home, 'linked')
  await mkdir(linked)
  await symlink(local, join(linked, 'models-v1'), 'junction')
  const bad = createModels({ ...options, data: linked })
  await assert.rejects(bad.remove(other))
  await assert.rejects(resolveModel({ root, data: linked }, other))
  assert(existsSync(join(local, other)))
  await unlink(join(linked, 'models-v1'))
  bad.close()
  models.close()
  assert(!models.install(last))
  assert.equal(calls.length, 0)
  console.log('PASS model pins, offline checks, cancel, resume, digest, redirect, priority and safe removal')
} finally {
  models.close()
  const safe = await realpath(home)
  assert.equal(dirname(safe), await realpath(directory))
  assert.match(basename(safe), /^models-test-[a-zA-Z0-9]+$/)
  await rm(safe, { recursive: true, force: true, maxRetries: 3 })
}
