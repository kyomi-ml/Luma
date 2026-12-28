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
import { open, stat, lstat, rm, rename } from 'node:fs/promises'
import { cloudUsage, inspectBatch } from './cacheCare.mjs'
import { Readable } from 'node:stream'
import { pipeline } from 'node:stream/promises'
import { planPlaylists } from './playlist-sync.mjs'
import { exchangeQueue, queueHead } from './queue-sync.mjs'
import { parseState } from '../cloud/input.mjs'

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
    uploadKey = null,
    exchanging = null,
    queueSelection = null,
    budget = null,
    session = new AbortController()
  const current = () => String(account()?.uid ?? '')
  const root = (uid) => join(data, 'cloud-v1', uid)
  const key = (uid) => join(root(uid), 'session.bin')
  function saved(uid) {
    if (!existsSync(key(uid))) return null
    const saved = JSON.parse(safeStorage.decryptString(readFileSync(key(uid))))
    return saved.base === base && saved.uid === uid ? saved : null
  }
  const consentFile = (uid, type) => join(root(uid), type + '-sync.bin')
  function consent(uid, deviceId, type = 'playlist') {
    if (!resource.test(deviceId)) return null
    try {
      const value = JSON.parse(safeStorage.decryptString(readFileSync(consentFile(uid, type))))
      if (
        value.uid === uid &&
        value.base === base &&
        value.deviceId === deviceId &&
        typeof value.enabled === 'boolean' &&
        (type === 'queue'
          ? value.head === null || validId.test(value.head)
          : Array.isArray(value.seen) && value.seen.every((hash) => validId.test(hash)))
      )
        return value
    } catch {}
    return null
  }
  function writeConsent(uid, deviceId, enabled, receipt, type = 'playlist') {
    const path = consentFile(uid, type)
    const field = type === 'queue' ? 'head' : 'seen'
    writeFileSync(
      path + '.tmp',
      safeStorage.encryptString(JSON.stringify({ uid, base, deviceId, enabled, [field]: receipt })),
    )
    renameSync(path + '.tmp', path)
  }
  function disconnect(forget = true) {
    const uid = current()
    pending = null
    budget = null
    queueSelection = null
    session.abort()
    session = new AbortController()
    transfer?.abort()
    exchanging?.abort()
    if (forget && /^\d{1,32}$/.test(uid)) rmSync(key(uid), { force: true })
  }
  function offline(uid) {
    if (!existsSync(root(uid))) return new Map()
    return new Map(
      readdirSync(root(uid), { withFileTypes: true })
        .filter((x) => x.isFile() && localName.test(x.name))
        .map(({name}) => [name.slice(0, 64), join(root(uid), name)]),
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
      signal.throwIfAborted()
      requireValue(current() === uid)
      if (r.status === 401 && credential && saved(uid)?.token === credential.token) disconnect()
      const failure = Error(error.message || 'Сервер отклонил запрос. Обновите список и повторите.')
      if (r.status === 409 && error.error === 'conflict') failure.code = 'conflict'
      throw failure
    }
    if (route.startsWith('/files/') && ['GET', 'HEAD'].includes(method)) return r
    const reply = await r.json()
    signal.throwIfAborted()
    requireValue(current() === uid)
    return reply
  }
  async function exchange(context, deviceId, signal, type = 'playlist', adopt) {
    const { uid } = context
    const sessionToken = saved(uid)?.token
    const previous = consent(uid, deviceId, type)
    requireValue(
      previous?.enabled && sessionToken && (type === 'queue' || Array.isArray(context.owned)),
      type === 'queue' ? 'Включите обмен очередью на этом ПК.' : 'Включите обмен плейлистами на этом ПК.',
    )
    const check = () => {
      signal.throwIfAborted()
      const now = saved(uid)
      requireValue(
        uid === current() &&
          !account()?.offline &&
          now?.deviceId === deviceId &&
          now.token === sessionToken &&
          consent(uid, deviceId, type)?.enabled,
        'Обмен приостановлен. Проверьте подключение профиля.',
      )
    }
    const api = (path, method, body) => {
      check()
      return send(uid, path, method, body, {}, signal)
    }
    if (type === 'queue' && context.privateMode !== false)
      throw Error('Обмен очередью недоступен в приватном режиме.')
    const me = await api('/me')
    requireValue(me.account?.id === uid && me.deviceId === deviceId, 'Сменился профиль облака.')
    if (type === 'queue') {
      const selected = queueSelection?.uid === uid && queueSelection.deviceId === deviceId &&
        queueSelection.revision === adopt ? queueSelection : null
      const { head, ...result } = await exchangeQueue(context, previous.head, adopt, api, selected?.head)
      check()
      if (selected === queueSelection) queueSelection = null
      if (head && previous.head !== head) writeConsent(uid, deviceId, true, head, type)
      return result
    }
    for (let attempt = 0; ; attempt++) {
      const state = await api('/state')
      const media = await api('/files')
      const available = new Set(media.files.map((t) => t.id))
      const plan = planPlaylists({
        state,
        playlists: context.playlists,
        owned: new Map(context.owned),
        available,
        seen: new Set(previous.seen),
      })
      const { data, confirmed, ...result } = plan
      let snapshot = state
      if (result.sent) {
        try {
          snapshot = await api('/state', 'PUT', { revision: state.revision, data })
        } catch (error) {
          if (error.code === 'conflict' && !attempt) continue
          throw error
        }
        requireValue(
          snapshot.revision === state.revision + 1 &&
            parseState(snapshot.data, available) === parseState(data, available),
          'Сервер не подтвердил версию плейлистов. Обновите облако.',
        )
      }
      check()
      if (JSON.stringify(previous.seen) !== JSON.stringify(confirmed))
        writeConsent(uid, deviceId, true, confirmed)
      return { snapshot, ...result }
    }
  }
  async function ownedSizes(uid, context, q, signal) {
    const allowed = new Set(context.keys)
    requireValue(Array.isArray(q.keys) && q.keys.length <= 100000)
    const keys = [...new Set(q.keys.filter((k) => typeof k === 'string' && allowed.has(k)))]
    const sizes = await inspectBatch(
      keys,
      async (key) => {
        const path = files[key]
        if (!path) return { key, issue: 'missing' }
        if (!sourceAllowed.test(extname(path))) return { key, issue: 'format' }
        try {
          const info = await lstat(path)
          if (!info.isFile() || !info.size || info.size > 1024 * MiB) return { key, issue: 'format' }
          return { key, size: info.size, modified: info.mtimeMs }
        } catch {
          return { key, issue: 'missing' }
        }
      },
      signal,
    )
    requireValue(current() === uid)
    return sizes
  }
  async function upload(uid, context, q, signal) {
    const path = context.source?.path
    requireValue(
      path && path === files[q.key] && q.key === context.source.key && sourceAllowed.test(extname(path)),
      'Файл не принадлежит этому профилю.',
    )
    const info = await lstat(path)
    const { size } = info
    const expected = context.source.digest
    requireValue(info.isFile() && size > 0 && size <= 1024 * MiB, 'Размер файла должен быть не больше 1 ГиБ.')
    requireValue(
      (!expected || !q.digest || expected === q.digest) &&
        (q.expectedSize === undefined || q.expectedSize === size) &&
        (q.modified === undefined || q.modified === info.mtimeMs),
      'Запись изменилась. Пересканируйте папку.',
    )
    const id = await sha(path, signal)
    requireValue(
      (!expected || expected === id) && (!q.digest || q.digest === id),
      'Запись изменилась. Пересканируйте папку.',
    )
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
    const existing = existsSync(target) && (await lstat(target))
    const partial = existsSync(part) && (await lstat(part))
    requireValue((!existing || existing.isFile()) && (!partial || (partial.isFile() && partial.nlink === 1)))
    if (existing && (await sha(target, signal)) === id) return { id }
    let offset = partial?.size || 0
    // One disk inventory per contiguous batch. Any failed write invalidates
    // the balance, so a resumed partial holds its actual number of bytes.
    const previous = budget
    budget = null
    let next = null
    const limit = q.quotaMiB ?? 0
    requireValue(Number.isSafeInteger(limit) && limit >= 0 && limit <= 102400)
    if (limit) {
      const sameBatch =
        typeof q.batch === 'string' &&
        q.batch &&
        previous?.uid === uid &&
        previous.batch === q.batch &&
        previous.expires > Date.now()
      let used = previous?.used
      if (!sameBatch) {
        const usage = await cloudUsage(data, uid, signal)
        used = usage.copies + usage.partials
      }
      if (used - offset + size > limit * MiB) {
        // A smaller following track can still fit.
        budget = previous && sameBatch ? previous : { uid, batch: q.batch, used, expires: Date.now() + 60000 }
        return { quota: true }
      }
      next = {
        uid,
        batch: q.batch,
        used: used - offset + size - (existing?.size || 0),
        expires: sameBatch ? previous.expires : Date.now() + 60000,
      }
    }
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
    budget = next
    return { id }
  }
  async function request(context, q) {
    const uid = context.uid
    requireValue(/^\d{1,32}$/.test(uid) && uid === current(), 'Сменился профиль. Откройте настройки заново.')
    const api = (...args) => send(uid, ...args)
    const id = q.id
    switch (q.op) {
      case 'circle':
        return api('/circle','POST',q.entry)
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
        const credential = saved(uid)
        const deviceId = credential?.deviceId
        return {
          connected: !!credential,
          deviceId,
          playlistEnabled: !!consent(uid, deviceId)?.enabled,
          queueEnabled: !!consent(uid, deviceId, 'queue')?.enabled,
          local: [...disk.keys()],
          cached,
        }
      }
      case 'queueConsent':
      case 'playlistConsent': {
        const { deviceId, enabled } = q
        requireValue(
          resource.test(deviceId) && saved(uid)?.deviceId === deviceId && typeof enabled === 'boolean',
        )
        exchanging?.abort()
        if (q.op === 'queueConsent') {
          queueSelection = null
          writeConsent(uid, deviceId, enabled, enabled ? consent(uid, deviceId, 'queue')?.head ?? null : null, 'queue')
        } else writeConsent(uid, deviceId, enabled, consent(uid, deviceId)?.seen || [])
        return { enabled }
      }
      case 'syncQueue':
      case 'syncPlaylists': {
        requireValue(!exchanging && !transfer, 'Дождитесь окончания передачи или остановите её.')
        const active = (exchanging = new AbortController())
        try {
          return await exchange(context, q.deviceId, active.signal, q.op === 'syncQueue' ? 'queue' : 'playlist', q.adopt)
        } finally {
          if (exchanging === active) exchanging = null
        }
      }
      case 'owned': {
        if(q.sizes!==true) return context.keys
        requireValue(!transfer)
        const active = (transfer=new AbortController())
        try {
          return await ownedSizes(uid,context,q,active.signal)
        } finally {
          if(transfer===active) transfer=null
        }
      }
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
        // A live library edit may reach us after this row already finished.
        // Do not abort the next file or a separate playlist/queue exchange.
        if (typeof q.uploadKey === 'string') {
          if (q.uploadKey === uploadKey) transfer?.abort()
          return
        }
        transfer?.abort()
        exchanging?.abort()
        return
      case 'upload':
      case 'download': {
        requireValue(saved(uid) && !transfer, 'Дождитесь окончания передачи или остановите её.')
        const active = (transfer = new AbortController())
        uploadKey = q.op === 'upload' ? q.key : null
        try {
          return q.op === 'upload'
            ? await upload(uid, context, q, active.signal)
            : await download(uid, q, active.signal)
        } finally {
          if (transfer === active) {
            transfer = null
            uploadKey = null
          }
        }
      }
      case 'remove': {
        requireValue(validId.test(id) && !transfer)
        budget = null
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
      case 'state': {
        const snapshot = await api('/state')
        // Capture the verified queue at the explicit hand-off. A later playlist
        // refresh must neither grant permission nor replace this selection.
        if (Number.isSafeInteger(q.confirmQueue) && q.confirmQueue === snapshot.revision &&
            snapshot.data.queue.length && q.deviceId === saved(uid)?.deviceId &&
            consent(uid, q.deviceId, 'queue')?.enabled)
          queueSelection = { uid, deviceId: q.deviceId, revision: snapshot.revision, head: queueHead(snapshot.data) }
        return snapshot
      }
      case 'save': {
        const deviceId = saved(uid)?.deviceId
        const result = await api('/state', 'PUT', { revision: q.revision, data: q.data })
        queueSelection = null
        if (deviceId && saved(uid)?.deviceId === deviceId && consent(uid, deviceId, 'queue')?.enabled)
          writeConsent(uid, deviceId, true, queueHead(result.data), 'queue')
        return result
      }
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
