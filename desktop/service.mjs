import { createServer } from 'node:http'
import { createInterface } from 'node:readline'
import { randomUUID } from 'node:crypto'
import { createReadStream, statSync, existsSync, unlinkSync } from 'node:fs'
import { join, extname } from 'node:path'
import { fork } from 'node:child_process'
import { Readable } from 'node:stream'
import { createModels } from './models.mjs'
import { createPersonalCloud } from './cloud-client.mjs'
import { setupCatalog } from './catalog.mjs'
import { helpers } from './bridge.mjs'
import { inspectAudio, folderTask, cancelFolder, pathKey, readCatalogTags } from './folders.mjs'
import { inspectFlac } from './quality.mjs'
import { phone, checkVersion } from './phone.mjs'
const data = process.argv[2]
const Dpapi = require('./dpapi.node')
const safeStorage = {
  isEncryptionAvailable: () => true,
  encryptString: (t) => Buffer.from(Dpapi.protectData(Buffer.from(t), null, 'CurrentUser')),
  decryptString: (b) => Buffer.from(Dpapi.unprotectData(b, null, 'CurrentUser')).toString(),
}
const write = (msg) => process.stdout.write(JSON.stringify(msg) + '\n')
let code
function send(event, payload) {
  if (event === 'authError' || event === 'account') code = null
  if (event === 'code') code = { value: payload.code, expires: Date.now() + 1000 * payload.expires }
  write({ event, data: payload })
}
// The Rust database owns persistence. This index lives only for the process lifetime.
const files = Object.create(null)
const byPath = new Map()
function mediaKey(path, bindings) {
  const id = byPath.get(pathKey(path)) || randomUUID()
  bindings[id] = files[id] || path
  return id
}
const { methods, restore } = setupCatalog(data, safeStorage, send, files)
const models = createModels({ root: __dirname, data, send })
const personal = createPersonalCloud({data,safeStorage,account:methods.account,files})
const audioTools = helpers({
  root: __dirname,
  files,
  send,
  utilityProcess: {
    fork(file) {
      const child = fork(file, [], {
        serialization: 'advanced',
        env: { ...process.env, NOCTLUME_MODELS_DATA: data },
        windowsHide: true,
        stdio: ['ignore', 'ignore', 'ignore', 'ipc'],
      })
      child.postMessage = (msg, done) => child.send(msg, done)
      return child
    },
  },
})
const remote = phone(send)
const sources = new Map()
const prefix = '/' + randomUUID() + '/'
let base
const appOrigin = 'http://tauri.localhost'
const local = createServer(async (req, res) => {
  const fail = (status = 400) => {
    if (!res.headersSent) res.writeHead(status)
    res.end()
  }
  try {
    if (
      req.headers.host !== '127.0.0.1:' + local.address().port ||
      !req.url.startsWith(prefix) ||
      (req.headers.origin && req.headers.origin !== appOrigin)
    )
      return fail(403)
    res.setHeader('Access-Control-Allow-Origin', appOrigin)
    res.setHeader('Access-Control-Allow-Methods', 'GET,POST,HEAD,OPTIONS')
    res.setHeader('Access-Control-Allow-Headers', 'range,content-type')
    res.setHeader('Access-Control-Allow-Private-Network', 'true')
    res.setHeader('Cache-Control', 'no-store')
    if (req.method === 'OPTIONS') return fail(204)
    const [area, key] = req.url.slice(prefix.length).split('/')
    if (req.method === 'POST' && (area === 'pcm' || area === 'split')) {
      const expected = area === 'pcm' ? 8192 : 2751840
      if (Number(req.headers['content-length']) !== expected) return fail()
      const chunks = []
      for await (const b of req) chunks.push(b)
      const buf = Buffer.concat(chunks)
      if (buf.byteLength !== expected) return fail()
      const f = new Float32Array(buf.buffer, buf.byteOffset, buf.byteLength / 4)
      if (area === 'pcm') {
        return fail(audioTools.actions.pcm(key, f) ? 204 : 429)
      }
      const parts = await audioTools.actions.infer('split', f)
      return res.end(Buffer.from(parts.buffer, parts.byteOffset, parts.byteLength))
    }
    if (!['GET', 'HEAD'].includes(req.method)) return fail(405)
    const range = req.headers.range
    if (range && !/^bytes=\d*-\d*$/.test(range)) return fail(416)
    const cached=area==='files' && key?.startsWith('cloud-') ? await personal.media(key,req,res) : null
    if (cached===true)return
    if (area === 'files' && (cached || Object.hasOwn(files, key))) {
      const path = cached || files[key],
        size = statSync(path).size
      const [start, finish] = range ? range.slice(6).split('-') : [0, '']
      const a = start === '' ? Math.max(0, size - Number(finish)) : Number(start)
      const b = start !== '' && finish ? Math.min(size - 1, Number(finish)) : size - 1
      if (a > b || !Number.isSafeInteger(a)) return fail(416)
      const mime = {
        wav: 'audio/wav',
        mp3: 'audio/mpeg',
        flac: 'audio/flac',
        m4a: 'audio/mp4',
        aac: 'audio/aac',
        webm: 'audio/webm',
        ogg: 'audio/ogg',
        opus: 'audio/ogg',
        png: 'image/png',
        jpg: 'image/jpeg',
        jpeg: 'image/jpeg',
        webp: 'image/webp',
      }
      res.writeHead(range ? 206 : 200, {
        'Content-Type': mime[extname(path).toLowerCase().slice(1)] || 'application/octet-stream',
        'Content-Length': b - a + 1,
        'Accept-Ranges': 'bytes',
        ...(range ? { 'Content-Range': 'bytes ' + a + '-' + b + '/' + size } : {}),
      })
      if (req.method === 'HEAD') return res.end()
      const stream = createReadStream(path, { start: a, end: b })
      res.once('close', () => stream.destroy())
      return stream.on('error', () => res.destroy()).pipe(res)
    }
    const source = area === 'stream' && sources.get(key)
    if (!source) return fail(404)
    const abort = new AbortController()
    res.once('close', () => abort.abort())
    const r = await fetch(source.url, {
      method: req.method,
      headers: range ? { range } : {},
      signal: AbortSignal.any([abort.signal, AbortSignal.timeout(180000)]),
    })
    if (!r.ok) return fail(r.status)
    for (const h of ['content-length', 'content-range', 'content-type', 'accept-ranges'])
      if (r.headers.has(h)) res.setHeader(h, r.headers.get(h))
    if (source.tag === 'Оригинал') res.setHeader('Content-Type', 'audio/mpeg')
    res.writeHead(r.status)
    if (!r.body) return res.end()
    const body =
      source.tag === 'FLAC · Lossless' && (!range || range.startsWith('bytes=0-'))
        ? inspectFlac(r.body, (label) => send('format', { url: base + 'stream/' + key, label }))
        : r.body
    Readable.fromWeb(body)
      .on('error', () => res.destroy())
      .pipe(res)
  } catch (error) {
    if (res.headersSent) res.destroy()
    else if (error.code === 'AI_BUSY') fail(409)
    else if (error.code === 'AI_LOAD') fail(422)
    else if (error.code === 'AI_TIMEOUT') fail(504)
    else if (error.code === 'AI_CANCELLED' || error.code === 'AI_EXIT') fail(503)
    else fail(502)
  }
})
const ready = new Promise((resolve) =>
  local.listen(0, '127.0.0.1', () => {
    base = 'http://127.0.0.1:' + local.address().port + prefix
    resolve(base)
  }),
)
const actions = {
  ...methods,
  ...audioTools.actions,
  ...remote.actions,
  modelsList: () => models.list(),
  modelInstall: (id) => models.install(id),
  modelCancel: (id) => models.cancel(id),
  modelRemove: (id) => models.remove(id),
  checkVersion,
  async init() {
    return ready
  },
  cacheSize() {
    try {
      return statSync(join(data, 'versions.json')).size
    } catch {
      return 0
    }
  },
  clearCache() {
    const path = join(data, 'versions.json')
    if (existsSync(path)) unlinkSync(path)
  },
  copyCode(value) {
    if (code?.value !== value || code.expires < Date.now()) throw Error('Код устарел')
    return code.value
  },
  async scanQuality(id) {
    return (await methods.stream(id, false, 'best')).tag
  },
  async stream(...args) {
    const s = await methods.stream(...args)
    if (!s.url.startsWith('https://')) throw Error('Источник недоступен')
    const k = randomUUID()
    sources.set(k, s)
    if (sources.size > 14) sources.delete(sources.keys().next().value)
    return { url: base + 'stream/' + k, tag: s.tag, preferred: !!s.preferred }
  },
  __cloud:personal.request,
  async __identity() {
    await Promise.race([restoring, new Promise((resolve) => setTimeout(resolve, 3000))])
    return methods.account()
  },
  __mount(paths, append = false) {
    if (!append) {
      audioTools.stopDirect()
      byPath.clear()
      for (const id of Object.keys(files)) delete files[id]
    }
    for (const [id, path] of Object.entries(paths)) {
      files[id] = path
      byPath.set(pathKey(path), id)
    }
  },
  __folder(action, work) {
    return folderTask(action, work, data)
  },
  __cancelFolder(id) {
    cancelFolder(id)
  },
  readCatalogTags(keys) {
    return readCatalogTags(files, keys)
  },
  async pick(type, paths) {
    const bindings = Object.create(null)
    const selected = []
    for (const file of paths) {
      const k = mediaKey(file, bindings)
      if (type === 'cover') {
        selected.push('nm://app/files/' + k)
        continue
      }
      const record = await inspectAudio(file, null, data, k)
      if (record.art) {
        const { key, path } = record.art
        bindings[key] = path
      }
      selected.push(record.track)
    }
    return { items: selected, bindings }
  },
}
const lines = createInterface({ input: process.stdin, crlfDelay: Infinity })
lines.on('line', async (line) => {
  let id
  try {
    const msg = JSON.parse(line)
    id = msg.id
    if (!Object.hasOwn(actions, msg.name) || !Array.isArray(msg.args)) throw Error('Нет команды')
    if (['login', 'stopLogin', 'logout'].includes(msg.name)) code = null
    if (msg.name === 'logout') {
      audioTools.stopDirect()
      personal.disconnect()
      sources.clear()
      remote.close()
    }
    const value = await actions[msg.name](...msg.args)
    write({ id, value: value ?? null })
  } catch (e) {
    write({
      id,
      error: /^[А-ЯЁ]/.test(e.message)
        ? e.message
        : 'Не удалось получить данные. Проверьте подключение и доступ к записи.',
    })
  }
})
lines.on('close', () => {
  models.close()
  remote.close()
  personal.disconnect(false)
  audioTools.cleanup()
  local.close()
  process.exit(0)
})
const restoring = restore()
