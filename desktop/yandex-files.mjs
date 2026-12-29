import { createHash } from 'node:crypto'
import { extname } from 'node:path'
import { createReadStream } from 'node:fs'
import { lstat } from 'node:fs/promises'
import { inspectBatch } from './cacheCare.mjs'

const MiB = 1024 ** 2
const requireValue = (ok, message = 'Проверьте параметры передачи.') => {
  if (!ok) throw Error(message)
}
const sha = async (path, signal) => {
  const digest = createHash('sha256')
  for await (const chunk of createReadStream(path, { signal })) digest.update(chunk)
  return digest.digest('hex')
}
const sourceAllowed = /^\.(mp3|wav|flac|m4a|ogg|opus|aac|webm)$/i

export function createYandexFiles({ account, files, library }) {
  let transfer = null, uploadKey = null
  const current = () => String(account()?.uid ?? '')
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
    signal.throwIfAborted()
    requireValue(current() === uid && path === files[q.key])
    return library.upload({ uid, path, id, info, q, signal })
  }
  async function request(context, q) {
    const uid = context.uid
    requireValue(/^\d{1,32}$/.test(uid) && uid === current(), 'Сменился профиль. Откройте настройки заново.')

    switch (q.op) {
      case 'files':
        requireValue(q.destination === 'yandex')
        return library.inventory(uid, q.automatic === true)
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
      case 'cancel':
        // A live library edit may reach us after this row already finished.
        // Do not abort the next file or a separate playlist/queue exchange.
        if (typeof q.uploadKey === 'string') {
          if (q.uploadKey === uploadKey) transfer?.abort()
          return
        }
        transfer?.abort()
        return
      case 'upload': {
        requireValue(q.destination === 'yandex' && !transfer, 'Дождитесь окончания передачи или остановите её.')
        const active = (transfer = new AbortController())
        uploadKey = q.key
        try {
          return await upload(uid, context, q, active.signal)
        } finally {
          if (transfer === active) {
            transfer = null
            uploadKey = null
          }
        }
      }
      default: throw Error('Нет команды')
    }
  }
  return { request, disconnect: () => transfer?.abort() }
}
