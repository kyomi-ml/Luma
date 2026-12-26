import { createHash } from 'node:crypto'
import { join, extname } from 'node:path'
import {
  createReadStream,
  existsSync,
  readFileSync,
  renameSync,
  writeFileSync,
  rmSync,
  mkdirSync,
  readdirSync,
} from 'node:fs'
import { open, stat, rm, rename } from 'node:fs/promises'
import { Readable } from 'node:stream'
import { pipeline } from 'node:stream/promises'

const validId = /^[a-f0-9]{64}$/
const resource = /^[a-f0-9]{32}$/
const MiB = 1024 ** 2
const requireValue = (ok, message = 'Проверьте параметры облака.') => {
  if (!ok) throw Error(message)
}
const sha = async (path, signal) => {
  const digest = createHash('sha256')
  for await (const chunk of createReadStream(path, { signal })) digest.update(chunk)
  return digest.digest('hex')
}
const formats = {
  'audio/mpeg': 'mp3',
  'audio/flac': 'flac',
  'audio/ogg': 'ogg',
  'audio/mp4': 'm4a',
  'audio/wav': 'wav',
  'audio/webm': 'webm',
  'audio/aac': 'aac',
}
const nameFor = (id, type) => id + '.' + (formats[type] || 'audio')
const localName = /^([a-f0-9]{64})\.(mp3|flac|ogg|m4a|wav|webm|aac|audio)$/
const sourceAllowed = /^\.(mp3|wav|flac|m4a|ogg|opus|aac|webm)$/i

export function createPersonalCloud({
  data,
  safeStorage,
  account,
  files,
  base = 'https://music.yukihoshi.online/api/v1',
  fetchImpl = fetch,
}) {
  let pending = null,
    transfer = null,
    session = new AbortController()
  const current = () => String(account()?.uid ?? '')
  const root = (uid) => join(data, 'cloud-v1', uid)
  const key = (uid) => join(root(uid), 'session.bin')
  function saved(uid) {
    if (!existsSync(key(uid))) return null
    const saved = JSON.parse(safeStorage.decryptString(readFileSync(key(uid))))
    return saved.base === base && saved.uid === uid ? saved : null
  }
  function disconnect(forget = true) {
    const uid = current()
    pending = null
    session.abort()
    session = new AbortController()
    transfer?.abort()
    if (forget && /^\d{1,32}$/.test(uid)) rmSync(key(uid), { force: true })
  }
  function offline(uid) {
    if (!existsSync(root(uid))) return new Map()
    return new Map(
      readdirSync(root(uid))
        .filter((x) => localName.test(x))
        .map((x) => [x.slice(0, 64), join(root(uid), x)]),
    )
  }
  async function send(uid, route, method = 'GET', body, headers = {}, extraSignal) {
    const auth = route.startsWith('/auth/')
    const credential = auth ? null : saved(uid)
    requireValue(current() === uid && (auth || credential), 'Подключите этот компьютер к облаку.')
    const binary = Buffer.isBuffer(body)
    const signal = AbortSignal.any([
      session.signal,
      AbortSignal.timeout(route.startsWith('/files/') ? 1800000 : 60000),
      ...(extraSignal ? [extraSignal] : []),
    ])
    const r = await fetchImpl(base + route, {
      method,
      signal,
      redirect: 'error',
      headers: {
        'X-Noctlume': '1',
        ...(credential ? { Authorization: 'Bearer ' + credential.token } : {}),
        'Content-Type': binary ? 'application/octet-stream' : 'application/json',
        ...headers,
      },
      body: binary ? body : JSON.stringify(body),
    })
    signal.throwIfAborted()
    requireValue(current() === uid)
    if (!r.ok) {
      const error = await r.json().catch(() => ({}))
      if (r.status === 401 && credential && saved(uid)?.token === credential.token) disconnect()
      throw Error(error.message || 'Сервер отклонил запрос. Обновите список и повторите.')
    }
    return route.startsWith('/files/') && ['GET', 'HEAD'].includes(method) ? r : r.json()
  }
  async function upload(uid, context, q, signal) {
    const path = context.source?.path
    requireValue(
      path && path === files[q.key] && q.key === context.source.key && sourceAllowed.test(extname(path)),
      'Файл не принадлежит этому профилю.',
    )
    const size = (await stat(path)).size
    requireValue(size > 0 && size <= 1024 * MiB, 'Размер файла должен быть не больше 1 ГиБ.')
    const id = await sha(path, signal)
    requireValue(!q.digest || q.digest === id, 'Запись изменилась. Пересканируйте папку.')
    const init = await send(
      uid,
      '/uploads',
      'POST',
      { id, size, title: q.title, artist: q.artist, seconds: q.seconds },
      {},
      signal,
    )
    if (!init.complete) {
      let offset = init.offset
      requireValue(Number.isSafeInteger(offset) && offset >= 0 && offset < size)
      const input = createReadStream(path, { signal, start: offset, highWaterMark: 4 * MiB })
      for await (const block of input) {
        requireValue(block.length <= 4 * MiB && current() === uid)
        const reply = await send(
          uid,
          '/uploads/' + id,
          'PATCH',
          block,
          { 'Upload-Offset': String(offset) },
          signal,
        )
        offset += block.length
        requireValue(reply.offset === offset && (offset !== size || reply.complete))
      }
      requireValue(offset === size, 'Передача прервана. Нажмите «Продолжить».')
    }
    return { id }
  }
  async function download(uid, q, signal) {
    const { id, size, type } = q
    requireValue(validId.test(id) && Number.isSafeInteger(size) && size > 0 && size <= 1024 * MiB)
    const target = join(root(uid), nameFor(id, type))
    const part = join(root(uid), id + '.part')
    if (existsSync(target) && (await sha(target, signal)) === id) return { id }
    let offset = existsSync(part) ? (await stat(part)).size : 0
    if (offset > size) {
      await rm(part)
      offset = 0
    }
    if (offset < size) {
      const r = await send(
        uid,
        '/files/' + id,
        'GET',
        undefined,
        offset ? { Range: 'bytes=' + offset + '-' } : {},
        signal,
      )
      requireValue(
        !offset ||
          (r.status === 206 &&
            r.headers.get('content-range') === 'bytes ' + offset + '-' + (size - 1) + '/' + size),
      )
      requireValue(Number(r.headers.get('content-length')) === size - offset)
      const out = await open(part, 'a')
      try {
        for await (const chunk of r.body) {
          signal.throwIfAborted()
          requireValue(offset + chunk.length <= size)
          await out.writeFile(chunk)
          offset += chunk.length
        }
        await out.sync()
      } finally {
        await out.close()
      }
    }
    requireValue(offset === size, 'Загрузка прервана. Продолжите, когда появится сеть.')
    if ((await sha(part, signal)) !== id) {
      await rm(part)
      throw Error('Копия повреждена. Скачайте запись заново.')
    }
    signal.throwIfAborted()
    await rename(part, target)
    return { id }
  }
  async function request(context, q) {
    const uid = context.uid
    requireValue(/^\d{1,32}$/.test(uid) && uid === current(), 'Сменился профиль. Откройте настройки заново.')
    const api = (...args) => send(uid, ...args)
    const id = q.id
    switch (q.op) {
      case 'status': {
        let cached = []
        try {
          cached = JSON.parse(readFileSync(join(root(uid), 'index.json'), 'utf8'))
        } catch {}
        const disk = offline(uid)
        const known = new Set(cached.map((t) => t.id))
        for (const [id, path] of disk)
          if (!known.has(id)) {
            cached.push({
              id,
              title: 'Офлайн-копия ' + id.slice(0, 8),
              artist: 'На этом ПК',
              seconds: 0,
              size: (await stat(path)).size,
              localOnly: true,
            })
          }
        return { connected: !!saved(uid), local: [...disk.keys()], cached }
      }
      case 'owned':
        return context.keys
      case 'start': {
        const { ticket, userCode, url } = await api('/auth/start', 'POST', { name: q.name || 'Мой ПК' })
        requireValue(url.startsWith('https://oauth.yandex.ru/authorize?') && /^\d{6}$/.test(userCode))
        pending = { uid, ticket }
        return { url, userCode }
      }
      case 'poll': {
        const login = pending
        requireValue(login?.uid === uid, 'Начните вход заново.')
        const { ticket } = login
        const check = await api('/auth/poll', 'POST', { ticket })
        if (check.state === 'pending') return { state: check.state }
        requireValue(check.account?.id === uid, 'Выберите тот же аккаунт Яндекса, что и в плеере.')
        if (!q.confirm) return { state: check.state, name: check.account.name }
        const result = await api(
          '/auth/poll',
          'POST',
          check.state === 'invite' ? { ticket, invite: q.invite } : { ticket, confirm: true },
        )
        requireValue(
          result.account?.id === uid && result.state === 'ready' && login === pending && current() === uid,
          'Проверьте приглашение.',
        )
        const record = { uid, base, token: result.token, deviceId: result.deviceId }
        mkdirSync(root(uid), { recursive: true })
        writeFileSync(key(uid) + '.tmp', safeStorage.encryptString(JSON.stringify(record)))
        renameSync(key(uid) + '.tmp', key(uid))
        pending = null
        return { state: 'ready' }
      }
      case 'cancel':
        transfer?.abort()
        return
      case 'upload':
      case 'download': {
        requireValue(saved(uid) && !transfer, 'Дождитесь окончания передачи или остановите её.')
        const active = (transfer = new AbortController())
        try {
          return q.op === 'upload'
            ? await upload(uid, context, q, active.signal)
            : await download(uid, q, active.signal)
        } finally {
          if (transfer === active) transfer = null
        }
      }
      case 'remove': {
        requireValue(validId.test(id) && !transfer)
        const path = offline(uid).get(id)
        if (path) await rm(path)
        await rm(join(root(uid), id + '.part'), { force: true })
        return
      }
      case 'info':
        return api('/me')
      case 'files': {
        const result = await api('/files')
        const index = join(root(uid), 'index.json')
        writeFileSync(index + '.tmp', JSON.stringify(result.files))
        renameSync(index + '.tmp', index)
        return result
      }
      case 'deleteCopy':
        requireValue(resource.test(id))
        return api('/backups/' + id, 'DELETE')
      case 'archive':
        requireValue(validId.test(id))
        return api('/files/' + id, 'DELETE')
      case 'state':
        return api('/state')
      case 'save':
        return api('/state', 'PUT', { revision: q.revision, data: q.data })
      case 'copies':
        return api('/backups')
      case 'backup':
        return api('/backups', 'POST', {})
      case 'restore':
        requireValue(resource.test(id))
        return api('/backups/' + id + '/restore', 'POST', { revision: q.revision })
      case 'commands':
        return api('/commands')
      case 'command':
        return api('/commands', 'POST', { deviceId: id, action: q.action })
      case 'revoke': {
        requireValue(resource.test(id))
        const self = saved(uid)?.deviceId === id
        await api('/devices/' + id, 'DELETE')
        if (self) disconnect()
        return { self }
      }
      case 'forget':
        disconnect()
        return
      default:
        throw Error('Нет такой команды облака.')
    }
  }
  async function media(key, req, res) {
    const uid = current()
    requireValue(key.startsWith('cloud-'))
    const id = key.slice(6)
    requireValue(/^\d{1,32}$/.test(uid) && validId.test(id))
    const copy = offline(uid).get(id)
    if (copy) return copy
    const abort = new AbortController()
    res.once('close', () => abort.abort())
    const r = await send(
      uid,
      '/files/' + id,
      req.method,
      undefined,
      req.headers.range ? { range: req.headers.range } : {},
      abort.signal,
    )
    res.writeHead(
      r.status,
      Object.fromEntries(
        ['content-type', 'content-length', 'content-range', 'accept-ranges']
          .filter((k) => r.headers.has(k))
          .map((k) => [k, r.headers.get(k)]),
      ),
    )
    if (req.method === 'HEAD') res.end()
    else await pipeline(Readable.fromWeb(r.body), res)
    return true
  }
  return { request, media, disconnect }
}
