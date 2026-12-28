import { createServer } from 'node:http'
import { homedir } from 'node:os'
import { resolve, join } from 'node:path'
import { pathToFileURL } from 'node:url'
import { authorization, page } from './auth.mjs'
import { check, fields, MiB, Problem, CHUNK } from './input.mjs'
import { Store } from './store.mjs'
import { transfers } from './uploads.mjs'
import { widgetDirectory } from './widget-network.mjs'
import { contacts } from './circle.mjs'

const prefix = '/api/v1'
const fallbackData = () => join(homedir(), '.noctlume-cloud')
function envInt(value, defaultValue, max) {
  const n = Number(value ?? defaultValue)
  check(Number.isSafeInteger(n) && n >= 1 && n <= max)
  return n
}
export function config(env = process.env) {
  const port = envInt(env.PORT, 8787, 65535)
  return {
    port,
    dir: resolve(env.NOCTLUME_DATA || fallbackData()),
    origin: env.NOCTLUME_ORIGIN || 'http://127.0.0.1:' + port,
    clientId: env.NOCTLUME_CLIENT_ID,
    clientSecret: env.NOCTLUME_CLIENT_SECRET,
    quota: envInt(env.NOCTLUME_QUOTA_MIB, 20480, 2 ** 30) * MiB,
    limit: envInt(env.NOCTLUME_LIMIT_MIB, 102400, 2 ** 30) * MiB,
    maxState: envInt(env.NOCTLUME_STATE_MIB, 64, 64) * MiB,
    maxFiles: envInt(env.NOCTLUME_MAX_FILES, 250000, 250000),
    slots: envInt(env.NOCTLUME_TRANSFER_SLOTS, 8, 8),
    freeReserve: envInt(env.NOCTLUME_RESERVE_MIB, 1024, 2 ** 30) * MiB,
  }
}
function json(res, value, status = 200) {
  res.writeHead(status, { 'Content-Type': 'application/json; charset=utf-8' })
  res.end(JSON.stringify(value))
}
function html(res, value, status = 200) {
  res.writeHead(status, { 'Content-Type': 'text/html; charset=utf-8' })
  res.end(value)
}
async function raw(req, limit) {
  check(!req.headers['content-encoding'], 415, 'encoding', 'Сжатие тела запроса не поддерживается.')
  const size = Number(req.headers['content-length'] ?? 0)
  const verify = (n) => check(n <= limit, 413, 'too_large', 'Превышен размер запроса.')
  verify(size)
  let length = 0
  const blocks = []
  for await (const part of req.iterator({ destroyOnReturn: false })) {
    length += part.length
    verify(length)
    blocks.push(part)
  }
  check(req.complete)
  return Buffer.concat(blocks, length)
}
async function body(req, limit = 16384) {
  check(
    req.headers['content-type']?.split(';')[0].trim().toLowerCase() === 'application/json',
    415,
    'json',
    'Нужен JSON.',
  )
  const bytes = await raw(req, limit)
  try {
    const value = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes))
    if (value && typeof value === 'object' && !Array.isArray(value)) return value
  } catch {}
  throw new Problem(400, 'json', 'Некорректный JSON.')
}

// Proxy limits should also be applied per real client. Ignore untrusted forwarded headers.
function limiter(now) {
  const counts = new Map()
  return (key, max) => {
    if (counts.size > 8192) for (const [id, bucket] of counts) if (bucket.until <= now()) counts.delete(id)
    let row = counts.get(key)
    if (!row || row.until <= now()) {
      check(counts.size < 16384, 429, 'busy', 'Слишком много подключений.')
      counts.set(key, (row = { until: now() + 60000, count: 0 }))
    }
    check(++row.count <= max, 429, 'rate', 'Слишком много запросов. Повторите через минуту.')
  }
}

export function createCloud(options = {}) {
  const settings = { ...config(), ...options }
  const { origin, maxState } = settings
  const base = new URL(origin)
  check(
    base.origin === origin &&
      (base.protocol === 'https:' ||
        (base.protocol === 'http:' && ['127.0.0.1', 'localhost', '[::1]'].includes(base.hostname))),
    500,
    'config',
    'Укажите HTTPS-адрес сервера без пути.',
  )
  const store = new Store(settings)
  const auth = authorization({ ...settings, store })
  const files = transfers({ ...settings, store })
  const rate = limiter(store.now)
  const widgetRoutes = widgetDirectory(settings.widgetLookup, store.now)
  const circle = contacts(store)
  let writing = false,
    collecting,
    closed = false
  function gc() {
    auth.prune()
    if (!collecting && !closed)
      collecting = files
        .collect()
        .catch(() => console.warn('Очистка файлов отложена.'))
        .finally(() => {
          collecting = null
        })
  }
  const timer = setInterval(gc, 60000).unref()
  async function handle(req, res) {
    const { method } = req
    check(typeof req.url === 'string' && req.url.startsWith('/') && !req.url.startsWith('//'))
    const url = new URL(req.url, origin)
    check(url.origin === origin)
    const path = url.pathname
    if (method === 'GET' && path === '/healthz') {
      store.stmt('SELECT 1').get()
      return json(res, { ok: true })
    }
    if (method === 'GET' && path === '/')
      return html(
        res,
        page(
          '<h1>Личное облако</h1><p>Чтобы подключить устройство, откройте настройки облака в noctlume для Windows. Для первого входа понадобится приглашение.</p>',
        ),
      )
    check(path.startsWith(prefix + '/'), 404, 'missing', 'Нет такого раздела.')
    const route = path.slice(prefix.length)
    if (method === 'GET' && route === '/soundcloud/routes' && !url.search) {
      rate('widget-routes:' + req.socket.remoteAddress, 180)
      return json(res, await widgetRoutes())
    }
    if (route.startsWith('/auth/')) {
      const addr = req.socket.remoteAddress
      rate('oauth:' + addr, 600)
      if (route === '/auth/start' && method === 'POST') {
        rate('start:' + addr, 30)
        return json(res, auth.start(await body(req)))
      }
      if (route === '/auth/poll' && method === 'POST') return json(res, auth.poll(await body(req)))
      if (route === '/auth/callback' && method === 'GET') {
        const cookie = await auth.exchange(url.searchParams)
        res.writeHead(303, { 'Set-Cookie': cookie, Location: prefix + '/auth/confirm' })
        return res.end()
      }
      if (route === '/auth/confirm' && method === 'GET') {
        const form = auth.form(req.headers.cookie)
        // With no-referrer, browsers submit this HTML form with Origin: null.
        // Only the clean confirmation URL may be sent back to this same origin.
        res.setHeader('Referrer-Policy', 'same-origin')
        return html(res, form)
      }
      if (route === '/auth/confirm' && method === 'POST') {
        check(req.headers.origin === origin, 403, 'origin', 'Проверьте адрес сервера и повторите вход.')
        check(req.headers['content-type']?.split(';')[0] === 'application/x-www-form-urlencoded', 415)
        const code = new URLSearchParams((await raw(req, 1024)).toString()).get('code')
        res.setHeader('Set-Cookie', auth.approve(req.headers.cookie, code))
        return html(
          res,
          page('<h1>Компьютер подтверждён</h1><p>Закройте эту вкладку и завершите вход в плеере.</p>'),
        )
      }
      throw new Problem(404, 'missing', 'Страница не найдена.')
    }

    const token = /^Bearer ([\w-]{43})$/.exec(req.headers.authorization ?? '')?.[1]
    let session = store.auth(token)
    const { uid } = session
    const input = async (limit) => {
      const data = await body(req, limit)
      session = store.auth(token)
      return data
    }
    rate('session:' + session.device, 3000)
    if (method === 'POST' && route === '/circle') {
      rate('circle:' + uid, 180)
      const request = await input(72 * 1024)
      check(request && typeof request.action === 'string')
      if (request.action === 'invite' || request.action === 'join') rate('friends:' + uid, 18)
      return json(res, circle(session.uid,request))
    }
    if (method === 'GET' && route === '/me') return json(res, store.me(session))
    const device = /^\/devices\/([a-f0-9]{32})$/.exec(route)
    if (device && method === 'DELETE') return json(res, store.revoke(uid, device[1]))

    if (route === '/state' && method === 'GET') return json(res, store.profile(uid))
    if (route === '/state' && method === 'PUT') {
      check(!writing, 429, 'busy', 'Идёт запись профиля. Повторите запрос.')
      writing = true
      try {
        const record = await input(maxState)
        await files.room(2 * maxState)
        session = store.auth(token)
        fields(record, ['revision', 'data'])
        return json(res, store.saveProfile(uid, record.revision, record.data))
      } finally {
        writing = false
      }
    }
    if (route === '/backups' && method === 'GET') return json(res, store.backups(uid))
    if (route === '/backups' && method === 'POST') {
      await files.room(2 * maxState)
      fields(await input(), [])
      return json(
        res,
        store.transaction(() => store.snapshot(uid)),
      )
    }
    const backup = /^\/backups\/([a-f0-9]{32})(\/restore)?$/.exec(route)
    if (backup && !backup[2] && method === 'DELETE') {
      const result = store.removeCopy(uid, backup[1])
      gc()
      return json(res, result)
    }
    if (backup && backup[2] && method === 'POST') {
      await files.room(3 * maxState)
      const data = await input()
      fields(data, ['revision'])
      return json(res, store.restore(uid, backup[1], data.revision))
    }

    if (method === 'GET' && route === '/files') return json(res, store.files(uid))
    if (method === 'POST' && route === '/uploads')
      return json(res, await files.begin(uid, token, await input()))
    const upload = /^\/uploads\/([a-f0-9]{64})$/.exec(route)
    if (upload && method === 'PATCH') {
      const value = req.headers['upload-offset']
      check(typeof value === 'string' && /^\d+$/.test(value))
      return json(res, await files.patch(uid, token, upload[1], Number(value), (max) => raw(req, max)))
    }
    const file = /^\/files\/([a-f0-9]{64})$/.exec(route)
    if (file && ['GET', 'HEAD'].includes(method)) return files.send(req, res, uid, token, file[1])
    if (file && method === 'DELETE') {
      const result = store.archive(uid, file[1])
      gc()
      return json(res, result)
    }
    if (route === '/commands' && method === 'POST') {
      const inputData = await input()
      fields(inputData, ['deviceId', 'action'])
      return json(res, store.command(session, inputData.deviceId, inputData.action))
    }
    if (route === '/commands' && method === 'GET') {
      check(req.headers['x-noctlume'] === '1')
      return json(res, store.take(session))
    }
    throw new Problem(404, 'missing', 'Нет такого раздела.')
  }
  const jobs = new Set()
  const server = createServer(
    { requestTimeout: 60000, headersTimeout: 12000, keepAliveTimeout: 5000 },
    (req, res) => {
      res.setHeader('Cache-Control', 'private, no-store')
      res.setHeader('Referrer-Policy', 'no-referrer')
      res.setHeader('X-Content-Type-Options', 'nosniff')
      res.setHeader('Cross-Origin-Resource-Policy', 'same-origin')
      res.setHeader(
        'Content-Security-Policy',
        "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; form-action 'self'; base-uri 'none'",
      )
      const task = handle(req, res)
        .catch((e) => {
          if (res.headersSent || res.destroyed) {
            res.destroy()
            return
          }
          if (!req.complete) {
            // A client may still be sending a block when its offset or size is
            // rejected. Drain bounded bodies so the structured error reaches it.
            const remaining = Number(req.headers['content-length'])
            if (!Number.isSafeInteger(remaining) || remaining > CHUNK + MiB)
              res.setHeader('Connection', 'close')
            req.resume()
          }
          let error = e
          if (!(error instanceof Problem)) {
            if (e?.code === 'ENOSPC' || e?.errcode === 13)
              error = new Problem(507, 'quota', 'Недостаточно места на сервере.')
            else error = new Problem(500, 'internal', 'Действие не завершено. Повторите позже.')
          }
          if (error.status === 429) res.setHeader('Retry-After', '60')
          if (req.url?.startsWith(prefix + '/auth/callback') || req.url?.startsWith(prefix + '/auth/confirm'))
            return html(
              res,
              page('<h1>Подключение не завершено</h1><p>' + error.message + '</p>'),
              error.status,
            )
          return json(res, { error: error.code, message: error.message }, error.status)
        })
        .finally(() => jobs.delete(task))
      jobs.add(task)
    },
  )
  server.timeout = 60000
  server.maxConnections = 128
  server.maxRequestsPerSocket = 256
  async function close() {
    if (closed) return
    closed = true
    clearInterval(timer)
    if (server.listening)
      await new Promise((resolve) => {
        server.close(resolve)
        server.closeAllConnections()
      })
    await Promise.allSettled([...jobs, collecting])
    store.close()
  }
  return { server, store, close, collect: files.collect }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.umask(0o077)
  const opts = config()
  const cloud = createCloud(opts)
  cloud.server.listen(opts.port, '127.0.0.1', () => {
    console.log('noctlume · http://127.0.0.1:' + opts.port)
    if (!opts.clientId || !opts.clientSecret) console.warn('Яндекс ID не настроен. Вход закрыт.')
  })
  process.once('SIGINT', cloud.close)
  process.once('SIGTERM', cloud.close)
}
