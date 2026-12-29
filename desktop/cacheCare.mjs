import { randomUUID } from 'node:crypto'
import { join } from 'node:path'
import { lstat, open, readdir, unlink } from 'node:fs/promises'

const cover = /^art-[a-f0-9]{64}\.(?:jpeg|png|webp)$/
const formats = ['mp3', 'flac', 'm4a', 'wav', 'ogg', 'aac', 'webm', 'audio']
const copy = new RegExp('^[a-f0-9]{64}\\.(' + formats.join('|') + ')$')
const partial = /^[a-f0-9]{64}\.part$/
const maxAge = 24 * 60 * 60 * 1000

async function inspect(path) {
  try {
    return await lstat(path)
  } catch (e) {
    if (e.code !== 'ENOENT') throw e
    return null
  }
}

// Slow disks and removable drives should never accumulate a queue of
// hundreds of thousands of stat calls. Report no path or raw exception.
export async function inspectBatch(keys, inspectOne, signal) {
  const values = new Array(keys.length)
  let next = 0
  async function visit() {
    while (next < keys.length) {
      signal?.throwIfAborted()
      const i = next++
      values[i] = await inspectOne(keys[i])
    }
  }
  await Promise.all(Array.from({ length: Math.min(8, keys.length) }, visit))
  signal?.throwIfAborted()
  return values
}

// Old installations may still have downloaded copies. They stay local,
// read-only and scoped to the signed-in profile. Never follow links or
// fetch a replacement for a missing file.
async function savedFolder(data, uid) {
  if ((typeof uid !== 'string' && typeof uid !== 'number') || !/^\d{1,32}$/.test(uid)) return null
  const root = join(data, 'cloud-v1')
  const dir = join(root, String(uid))
  for (const path of [root, dir]) {
    if (!(await inspect(path))?.isDirectory()) return null
  }
  return dir
}

// Seeking generates repeated Range requests. Check only the supported names
// for this digest instead of rebuilding the entire profile index every time.
export async function savedCopy(data, uid, digest) {
  if (typeof digest !== 'string' || !/^[a-f0-9]{64}$/.test(digest)) return null
  const dir = await savedFolder(data, uid)
  if (!dir) return null
  for (const ext of formats) {
    const path = join(dir, digest + '.' + ext)
    const info = await inspect(path)
    if (info?.isFile()) return { path, size: info.size }
  }
  return null
}

const label = (text) => typeof text === 'string' && text.length <= 512 && !/[\u0000-\u001f\u007f]/.test(text)

// The old index can contain remote-only tracks and stale metadata. Limit reads
// to the original format and never use its entries to construct file paths.
async function savedLabels(dir, copies) {
  const path = join(dir, 'index.json')
  const info = await inspect(path)
  if (!info?.isFile() || info.nlink !== 1 || !info.size || info.size > 64 * 1024 ** 2) return
  const file = await open(path, 'r')
  try {
    if (!sameFile(await file.stat(), info)) return
    const data = Buffer.alloc(info.size)
    if ((await file.read(data)).bytesRead !== data.length) return
    const rows = JSON.parse(data.toString('utf8'))
    if (!Array.isArray(rows) || rows.length > 300000) return
    for (const row of rows) {
      if (!copies.has(row?.id)) continue
      const { id, title, artist = '', seconds = 0 } = row
      if (!label(title) || !title.trim() || !label(artist)) continue
      if (!Number.isFinite(seconds) || seconds < 0 || seconds > 604800) continue
      copies.set(id, { id, title, artist, seconds })
    }
  } finally {
    await file.close()
  }
}

export async function savedCopies(data, uid) {
  const dir = await savedFolder(data, uid)
  if (!dir) return []
  const copies = new Map()
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    if (!entry.isFile() || !copy.test(entry.name)) continue
    const id = entry.name.slice(0, 64)
    copies.set(id, { id })
  }
  if (copies.size) await savedLabels(dir, copies).catch(() => {}) // A broken index cannot hide a local copy.
  return [...copies.values()]
}

// Cache cleanup must not remove earlier offline copies or partials.
export async function cloudUsage(data, uid, signal) {
  const result = { copies: 0, partials: 0, copyCount: 0, partialCount: 0 }
  if (!/^\d{1,32}$/.test(uid)) return result
  const root = join(data, 'cloud-v1')
  const dir = join(root, String(uid))
  for (const path of [root, dir]) {
    const stat = await inspect(path)
    if (!stat) return result
    if (!stat.isDirectory()) throw Error('Проверьте папку офлайн-копий.')
  }
  const names = (await readdir(dir)).filter((name) => copy.test(name) || partial.test(name))
  await inspectBatch(
    names,
    async (name) => {
      const info = await inspect(join(dir, name))
      if (!info?.isFile()) return
      if (partial.test(name)) {
        result.partials += info.size
        result.partialCount++
      } else {
        result.copies += info.size
        result.copyCount++
      }
    },
    signal,
  )
  return result
}

async function summary(data, uid, pinned) {
  if (!(await inspect(data))?.isDirectory()) throw Error('Проверьте папку приложения.')
  const [disk, names, versions, draft] = await Promise.all([
    cloudUsage(data, uid),
    readdir(data),
    inspect(join(data, 'versions.json')),
    inspect(join(data, 'versions.json.new')),
  ])
  let covers = 0
  let coverCount = 0
  await inspectBatch(
    names.filter((name) => cover.test(name)),
    async (name) => {
      const stamp = await inspect(join(data, name))
      if (stamp?.isFile()) {
        covers += stamp.size
        coverCount++
      }
    },
  )
  // Re-reading embedded covers requires an original that may no longer be
  // attached. Never classify them, a personal copy or a partial as expendable.
  const allowed = new Map()
  if (versions?.isFile() && !pinned) {
    if (draft?.isFile() && draft.nlink === 1 && draft.mtimeMs < Date.now() - maxAge)
      allowed.set('versions.json.new', draft)
    if (versions.nlink === 1) allowed.set('versions.json', versions)
  }
  const catalog = versions?.isFile() ? versions.size : 0
  const temp = (draft?.isFile() ? draft.size : 0) + disk.partials
  const bytes = catalog + temp + covers + disk.copies
  const reclaim = [...allowed.values()].reduce((acc, file) => acc + file.size, 0)
  return { allowed, report: { ...disk, bytes, reclaim, catalog, covers, coverCount, temp, pinned } }
}

function sameFile(file, prev) {
  return !!file && ['dev', 'ino', 'size', 'mtimeMs', 'ctimeMs', 'nlink'].every((k) => file[k] === prev[k])
}

export function cacheActions(data, files, account) {
  let preview, currentCheck
  const uid = () => String(account()?.uid ?? '')
  async function report(pinned) {
    const owner = uid()
    const { allowed, report } = await summary(data, owner, pinned)
    if (owner !== uid()) throw Error('Сменился профиль.')
    const token = randomUUID()
    preview = { owner, token, allowed, expires: Date.now() + 300000 }
    return { ...report, token }
  }

  return {
    async cacheReport(pinned) {
      return report(pinned !== false)
    },
    async clearCache(token, pinned) {
      const confirmed = preview
      preview = undefined
      if (
        !confirmed ||
        confirmed.token !== token ||
        confirmed.owner !== uid() ||
        confirmed.expires < Date.now()
      )
        throw Error('Обновите расчёт перед очисткой.')
      const { allowed } = await summary(data, confirmed.owner, pinned !== false)
      let freed = 0
      let kept = 0
      for (const [name, stamp] of confirmed.allowed) {
        const path = join(data, name)
        try {
          if (
            !sameFile(allowed.get(name), stamp) ||
            !sameFile(await inspect(path), stamp) ||
            uid() !== confirmed.owner
          ) {
            kept++
            continue
          }
          await unlink(path)
          freed += stamp.size
        } catch {
          kept++
        }
      }
      return { ...(await report(pinned !== false)), freed, kept }
    },
    async offlineAvailability(check, keys) {
      if (
        typeof check !== 'string' ||
        check.length > 64 ||
        !Array.isArray(keys) ||
        keys.length > 100000 ||
        keys.some((k) => typeof k !== 'string' || !k || k.length > 256)
      )
        throw Error('Проверьте список файлов.')
      currentCheck?.abort()
      const ctrl = (currentCheck = new AbortController())
      ctrl.id = check
      try {
        const unavailable = await inspectBatch(
          keys,
          async (k) => {
            if (!Object.hasOwn(files, k)) return k
            try {
              const info = await inspect(files[k])
              return info?.isFile() && info.size > 0 ? null : k
            } catch {
              return k
            }
          },
          ctrl.signal,
        )
        return unavailable.filter(Boolean)
      } finally {
        if (ctrl === currentCheck) currentCheck = undefined
      }
    },
    cancelAvailability(check) {
      if (currentCheck?.id === check) currentCheck?.abort()
    },
  }
}
