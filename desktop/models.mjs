import { setTimeout as wait } from 'node:timers/promises'
import { createHash } from 'node:crypto'
import { lstat, mkdir, open, rename, unlink } from 'node:fs/promises'
import { dirname, isAbsolute, join } from 'node:path'

const release = 'https://github.com/kyomi-ml/noctlume/releases/download/v1.1.0/'
// Pinned to the same files as scripts/restore-models.py. IPC accepts only these exact names.
const files = {
  'encoder_model_quantized.onnx': [51628446, '97f28d8295d231b7da721ded06fa8c034787df2122cd8f85b904abdc4d15bd53'],
  'decoder_model_quantized.onnx': [58560874, '7e4e602c31130176b086cd4bf31d6d08d44a6a367617e910870e0ea3e5408574'],
  'htdemucs.onnx': [165612636, 'd05c269d0178d2a72ad484b10b11dd370193fc923201c3b27a99f848745db70a'],
}
class ModelError extends Error {}
const unsafeFile = 'Проверьте папку моделей. Ссылки и посторонние типы файлов недопустимы.'
const damaged = 'Модель не прошла проверку размера или SHA-256. Загрузите её заново.'
function model({ root, data }, id) {
  if (typeof id !== 'string' || !Object.hasOwn(files, id)) throw new ModelError('Неизвестная модель')
  if (typeof root !== 'string' || typeof data !== 'string' || !isAbsolute(root) || !isAbsolute(data))
    throw new ModelError('Некорректная папка моделей')
  const [size, sha] = files[id]
  const bundled = join(root, 'models', id)
  const dir = join(data, 'models-v1')
  const external = join(dir, id)
  return { id, size, sha, bundled, dir, external, part: external + '.part' }
}
function row(m, state, bytes = 0, removable = false, source = null, error = '') {
  return { id: m.id, size: m.size, bytes, state, source, removable, error }
}
function message(error) {
  if (error instanceof ModelError) return error.message
  if (error.code === 'ENOSPC') return 'Недостаточно места для модели. Освободите место и продолжите загрузку.'
  if (['EPERM', 'EACCES', 'EBUSY'].includes(error.code)) return 'Закройте обработку и проверьте доступ к папке моделей.'
  return 'Не удалось загрузить модель. Проверьте подключение и повторите попытку.'
}
async function stat(path, directory = false) {
  try {
    const info = await lstat(path)
    if (directory ? !info.isDirectory() : !info.isFile() || info.nlink !== 1) throw new ModelError(unsafeFile)
    return info
  } catch (error) {
    if (error.code === 'ENOENT') return null
    throw error
  }
}
function sameFile(was, now) {
  if (!was || !now || was.dev !== now.dev || was.ino !== now.ino || now.nlink !== 1) throw new ModelError(unsafeFile)
}
async function verified(m, path, info, signal) {
  if (info?.size !== m.size) return false
  const file = await open(path, 'r')
  try {
    sameFile(info, await file.stat())
    const hash = createHash('sha256')
    const block = Buffer.allocUnsafe(256 * 1024)
    for (let left = m.size; left > 0;) {
      signal?.throwIfAborted()
      const { bytesRead } = await file.read(block, 0, Math.min(block.length, left))
      if (!bytesRead) return false
      hash.update(block.subarray(0, bytesRead))
      left -= bytesRead
    }
    const end = await stat(path)
    sameFile(info, end)
    return end.size === m.size && end.mtimeMs === info.mtimeMs && hash.digest('hex') === m.sha
  } finally {
    await file.close()
  }
}
async function bundledFile(m) {
  return (await stat(dirname(m.bundled), true)) && stat(m.bundled)
}
async function externalFiles(m) {
  if (!(await stat(m.dir, true))) return {}
  const [external, part] = await Promise.all([stat(m.external), stat(m.part)])
  return { external, part }
}
export async function resolveModel(options, id) {
  const m = model(options, id)
  if (await verified(m, m.bundled, await bundledFile(m))) return m.bundled
  if ((await stat(m.dir, true)) && (await verified(m, m.external, await stat(m.external)))) return m.external
  throw new ModelError('Установите модель в настройках noctlume.')
}
async function inspect(m, signal) {
  const bundled = await bundledFile(m)
  const { external, part } = await externalFiles(m)
  if (await verified(m, m.bundled, bundled, signal)) return row(m, 'ready', m.size, !!(external || part), 'bundled')
  if (await verified(m, m.external, external, signal)) return row(m, 'ready', m.size, true, 'external')
  if (part?.size && (part.size < m.size || (await verified(m, m.part, part, signal))))
    return row(m, 'partial', part.size, true)
  if (external || bundled || part?.size) return row(m, 'error', 0, !!(external || part), null, damaged)
  return row(m, 'missing', 0, !!part)
}

// GitHub sends a short-lived URL for the release asset. Never follow arbitrary redirects or expose the URL.
async function request(m, offset, signal) {
  const headers = { 'Accept-Encoding': 'identity' }
  if (offset) headers.Range = 'bytes=' + offset + '-'
  const opts = { headers, signal, redirect: 'manual', credentials: 'omit', referrerPolicy: 'no-referrer' }
  let response = await fetch(release + m.id, opts)
  if ([301, 302, 303, 307, 308].includes(response.status)) {
    await response.body?.cancel()
    const url = new URL(response.headers.get('location'))
    if (
      url.protocol !== 'https:' ||
      url.username ||
      url.password ||
      !['release-assets.githubusercontent.com', 'objects.githubusercontent.com'].includes(url.host) ||
      !url.pathname.startsWith('/github-production-release-asset/')
    )
      throw new ModelError('Неожиданный адрес загрузки модели.')
    response = await fetch(url, opts)
  }
  return response
}
async function download(m, part, offset, signal, progress) {
  const idle = new AbortController()
  const timer = setTimeout(() => idle.abort(), 30000)
  const transfer = AbortSignal.any([signal, idle.signal])
  let response, file
  try {
    response = await request(m, offset, transfer)
    const { status, headers, body } = response
    if (status === 200) offset = 0
    else if (!offset || status !== 206 || headers.get('content-range') !== `bytes ${offset}-${m.size - 1}/${m.size}`)
      throw new ModelError('Сервер не вернул запрошенную модель. Повторите попытку позже.')
    if (
      !body ||
      (headers.has('content-length') && Number(headers.get('content-length')) !== m.size - offset) ||
      (headers.has('content-encoding') && headers.get('content-encoding') !== 'identity')
    )
      throw new ModelError(damaged)
    transfer.throwIfAborted()
    if (!(await stat(m.dir, true))) throw new ModelError(unsafeFile)
    if (part) sameFile(part, await stat(m.part))
    file = await open(m.part, part ? 'r+' : 'wx+')
    const info = await file.stat()
    sameFile(info, await stat(m.part))
    if (part) sameFile(part, info)
    if (!offset) await file.truncate(0)
    else if (info.size !== offset) throw new ModelError(unsafeFile)
    progress(offset)
    let updated = Date.now()
    for await (const chunk of body) {
      transfer.throwIfAborted()
      timer.refresh()
      if (offset + chunk.length > m.size) throw new ModelError(damaged)
      for (let start = 0; start < chunk.length;) {
        const { bytesWritten } = await file.write(chunk, start, chunk.length - start, offset)
        if (!bytesWritten) throw new ModelError('Не удалось записать модель.')
        offset += bytesWritten
        start += bytesWritten
      }
      if (Date.now() - updated > 150) {
        progress(offset)
        updated = Date.now()
      }
    }
    if (offset !== m.size) throw new ModelError('Загрузка прервалась. Продолжите её с сохранённого места.')
    await file.sync()
  } finally {
    clearTimeout(timer)
    await file?.close()
    await response?.body?.cancel().catch(() => {})
  }
}
async function install(m, signal, emit) {
  // A failed TLS handshake or mid-stream disconnect must not discard a valid prefix.
  const transient = new Set(['ECONNRESET','EAI_AGAIN','ETIMEDOUT','UND_ERR_CONNECT_TIMEOUT','UND_ERR_SOCKET','UND_ERR_BODY_TIMEOUT'])
  for (let attempt = 0; ; attempt++) {
    try {
      return await transferModel(m, signal, emit)
    } catch (error) {
      signal.throwIfAborted()
      if (attempt >= 3 || (!transient.has(error.cause?.code) && error.name !== 'AbortError')) throw error
      await wait((500 + Math.random() * 250) * 2 ** attempt, undefined, { signal })
    }
  }
}

async function transferModel(m, signal, emit) {
  const before = await inspect(m, signal)
  if (before.state === 'ready') return before
  signal.throwIfAborted()
  await mkdir(m.dir, { recursive: true })
  const { part, external } = await externalFiles(m)
  let candidate = part
  if (before.state !== 'partial' || before.bytes !== m.size || part?.size !== m.size) {
    const offset = part && part.size < m.size ? part.size : 0
    signal.throwIfAborted()
    emit(row(m, 'downloading', offset, before.removable))
    await download(m, part, offset, signal, (bytes) => emit(row(m, 'downloading', bytes, true)))
    emit(row(m, 'verifying', m.size, true))
    candidate = await stat(m.part)
  }
  if (!(await verified(m, m.part, candidate, signal))) throw new ModelError(damaged)
  const current = await externalFiles(m)
  sameFile(candidate, current.part)
  if (candidate.size !== current.part.size || candidate.mtimeMs !== current.part.mtimeMs) throw new ModelError(damaged)
  if (external || current.external) sameFile(external, current.external)
  signal.throwIfAborted()
  await rename(m.part, m.external)
  return row(m, 'ready', m.size, true, 'external')
}

export function createModels({ root, data, send }) {
  const get = (id) => model({ root, data }, id)
  const jobs = new Map()
  const removing = new Set()
  let closed = false
  const publish = (item) => {
    if (!closed) send('model', item)
  }
  async function status(m) {
    if (jobs.has(m.id)) return jobs.get(m.id).row
    try {
      const item = await inspect(m)
      return jobs.get(m.id)?.row || item
    } catch (error) {
      return row(m, 'error', 0, false, null, message(error))
    }
  }
  return {
    list: () => Promise.all(Object.keys(files).map((id) => status(get(id)))),
    install(id) {
      const m = get(id)
      if (closed || jobs.has(id) || removing.has(id)) return false
      const job = { controller: new AbortController(), row: row(m, 'verifying') }
      const { signal } = job.controller
      jobs.set(id, job)
      publish(job.row)
      install(m, signal, (item) => {
        job.row = item
        publish(item)
      })
        .catch(async (error) => {
          const item = await inspect(m).catch(() => row(m, 'missing'))
          if (signal.aborted) return item
          return { ...item, state: 'error', error: message(error) }
        })
        .then((item) => {
          jobs.delete(id)
          publish(item)
        })
      return true
    },
    cancel(id) {
      get(id)
      const job = jobs.get(id)
      if (!job || job.controller.signal.aborted) return false
      job.controller.abort()
      return true
    },
    async remove(id) {
      const m = get(id)
      if (closed || jobs.has(id) || removing.has(id)) throw new ModelError('Дождитесь окончания операции с моделью.')
      removing.add(id)
      try {
        const { external, part } = await externalFiles(m)
        if (part) await unlink(m.part)
        if (external) await unlink(m.external)
        const item = await status(m)
        publish(item)
        return item
      } catch (error) {
        throw new ModelError(
          error instanceof ModelError ? error.message : 'Не удалось удалить модель. Проверьте доступ к папке.',
        )
      } finally {
        removing.delete(id)
      }
    },
    close() {
      closed = true
      for (const job of jobs.values()) job.controller.abort()
    },
  }
}
