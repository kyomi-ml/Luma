import { constants } from 'node:fs'
import { mkdir, open, statfs, unlink } from 'node:fs/promises'
import { createHash } from 'node:crypto'
import { join } from 'node:path'
import { byteRange, check, CHUNK, mediaType, MiB, parseUpload, Problem } from './input.mjs'
import { capacity } from './store.mjs'

const MAX_STREAMS = 16
const RETAIN_PARTIAL_MS = 7 * 86400000
const fileFlags = (constants.O_NOFOLLOW || 0) | constants.O_CREAT | constants.O_RDWR

export function transfers({ store, freeReserve = 1024 * MiB, slots = 8 }) {
  const active = new Set()
  let streams = 0
  let reserved = 0
  const path = (uid, id) => join(store.dir, 'audio', uid, id)
  const lock = (uid, id) => uid + ':' + id

  async function exclusive(uid, id, task) {
    const key = lock(uid, id)
    check(!active.has(key), 409, 'busy', 'Передача уже идёт. Повторите запрос после её завершения.')
    check(active.size < slots, 429, 'busy', 'Слишком много одновременных загрузок.')
    active.add(key)
    try {
      return await task()
    } finally {
      active.delete(key)
    }
  }

  async function room(bytes) {
    const info = await statfs(store.dir)
    if (info.bavail * info.bsize < freeReserve + reserved + bytes) capacity()
  }
  async function removePending(uid, id) {
    await unlink(path(uid, id)).catch((e) => {
      if (e.code !== 'ENOENT') throw e
    })
    store.stmt("DELETE FROM files WHERE uid=? AND id=? AND status='pending'").run(uid, id)
  }
  async function collect() {
    // Limit cleanup work per cycle, and never unlink active or retained media.
    const cutoff = store.now() - RETAIN_PARTIAL_MS
    const rows = store
      .stmt(
        "SELECT uid,id FROM files f WHERE (status='pending' AND touched<?) OR (status='archived' AND NOT EXISTS(SELECT 1 FROM retained r WHERE r.uid=f.uid AND r.file=f.id)) LIMIT 100",
      )
      .all(cutoff)
    for (const { uid, id } of rows) {
      const key = lock(uid, id)
      if (active.has(key)) continue
      active.add(key)
      try {
        const eligible = store
          .stmt(
            "SELECT 1 FROM files f WHERE uid=? AND id=? AND ((status='pending' AND touched<?) OR (status='archived' AND NOT EXISTS(SELECT 1 FROM retained r WHERE r.uid=f.uid AND r.file=f.id)))",
          )
          .get(uid, id, cutoff)
        if (!eligible) continue
        await unlink(path(uid, id)).catch((e) => {
          if (e.code !== 'ENOENT') throw e
        })
        store.stmt("DELETE FROM files WHERE uid=? AND id=? AND status!='ready'").run(uid, id)
      } finally {
        active.delete(key)
      }
    }
  }
  async function begin(uid, token, body) {
    const item = parseUpload(body)
    return exclusive(uid, item.id, async () => {
      await room(0)
      store.auth(token)
      return store.reserve(uid, item)
    })
  }
  async function patch(uid, token, id, offset, read) {
    return exclusive(uid, id, async () => {
      const file = store.file(uid, id)
      check(file && file.status === 'pending', 409, 'upload', 'Начните или возобновите загрузку.')
      check(
        Number.isSafeInteger(offset) && file.offset === offset,
        409,
        'offset',
        'Запросите текущую позицию загрузки.',
      )
      const block = await read(Math.min(CHUNK, file.size - offset))
      check(block.length > 0)
      const next = offset + block.length
      await room(block.length)
      reserved += block.length
      try {
        store.auth(token)
        await mkdir(join(store.dir, 'audio', uid), { recursive: true, mode: 0o700 })
        const handle = await open(path(uid, id), fileFlags, 0o600)
        let type
        try {
          const info = await handle.stat()
          check(info.isFile())
          // The file can be longer than the committed offset after a power loss.
          if (info.size < offset) {
            store.stmt("UPDATE files SET written=0 WHERE uid=? AND id=? AND status='pending'").run(uid, id)
            throw new Problem(409, 'offset', 'Нужна повторная передача файла.')
          }
          if (info.size > offset) await handle.truncate(offset)
          let written = 0
          while (written < block.length) {
            const result = await handle.write(block, written, block.length - written, offset + written)
            if (!result.bytesWritten) capacity()
            written += result.bytesWritten
          }
          await handle.sync()
          if (next === file.size) {
            const hash = createHash('sha256')
            const stream = handle.createReadStream({
              start: 0,
              end: file.size - 1,
              autoClose: false,
              highWaterMark: 256 * 1024,
            })
            let first
            for await (const part of stream) {
              first ??= part.subarray(0, 32)
              hash.update(part)
            }
            check(
              hash.digest('hex') === id,
              422,
              'digest',
              'Содержимое файла не совпало. Повторите передачу.',
            )
            type = mediaType(first)
          }
        } finally {
          await handle.close()
        }
        // Only this transaction makes the last block and verified MIME type visible.
        return store.checkpoint(token, id, offset, next, type)
      } catch (e) {
        if (e instanceof Problem && ['digest', 'type'].includes(e.code)) await removePending(uid, id)
        throw e
      } finally {
        reserved -= block.length
      }
    })
  }
  async function send(req, res, uid, token, id) {
    const file = store.file(uid, id)
    check(file?.status === 'ready', 404, 'missing', 'Запись не найдена.')
    check(streams < MAX_STREAMS, 429, 'busy', 'Слишком много потоков.')
    streams++
    let handle
    try {
      res.setHeader('Accept-Ranges', 'bytes')
      let range
      try {
        range = byteRange(req.headers.range, file.size)
      } catch (e) {
        res.setHeader('Content-Range', 'bytes */' + file.size)
        throw e
      }
      const { start, end } = range
      handle = await open(path(uid, id), constants.O_RDONLY | (constants.O_NOFOLLOW || 0))
      const stat = await handle.stat()
      check(stat.isFile() && stat.size === file.size, 503, 'unavailable', 'Файл временно недоступен.')
      store.auth(token)
      const headers = { 'Content-Type': file.type, 'Content-Length': String(end - start + 1) }
      if (req.headers.range) headers['Content-Range'] = 'bytes ' + start + '-' + end + '/' + file.size
      res.writeHead(req.headers.range ? 206 : 200, headers)
      if (req.method !== 'HEAD') {
        const source = handle.createReadStream({ start, end, autoClose: false, highWaterMark: 256 * 1024 })
        const stop = () => source.destroy()
        res.once('close', stop)
        try {
          for await (const part of source) {
            if (res.destroyed) break
            store.auth(token)
            check(store.file(uid, id)?.status === 'ready', 404)
            if (!res.write(part))
              await new Promise((resolve) => {
                const done = () => {
                  res.off('close', done)
                  res.off('drain', done)
                  resolve()
                }
                res.once('drain', done)
                res.once('close', done)
              })
          }
        } finally {
          res.off('close', stop)
        }
      }
      res.end()
    } finally {
      streams--
      await handle?.close()
    }
  }
  return { begin, patch, send, collect, room }
}
