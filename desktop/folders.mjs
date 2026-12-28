// Paths in these calls come exclusively from the native folder picker or the
// SQLite manifest. The WebView only receives counts and candidate labels.
import { createHash, randomUUID } from 'node:crypto'
import { createReadStream } from 'node:fs'
import { lstat, opendir, realpath, writeFile } from 'node:fs/promises'
import { basename, join, relative, isAbsolute, parse, sep } from 'node:path'
import { formatLabel } from './quality.mjs'
import { readGain } from './replayGain.mjs'
import { decodeChapters } from '../src/lyricTiming.mjs'

const music = /\.(?:mp3|m4a|aac|wav|ogg|opus|flac|webm)$/i
export const pathKey = (path) => (process.platform === 'win32' ? path.toLowerCase() : path)
const fileName = (path) => pathKey(basename(path))
const inside = (dir, path) => {
  const part = relative(dir, path)
  return !!part && !isAbsolute(part) && part !== '..' && !part.startsWith('..' + sep)
}
const cancelled = new Map()
export function cancelFolder(id) {
  cancelled.get(id)?.abort()
}

async function batchMap(items, fn, signal) {
  const out = []
  for (let i = 0; i < items.length; i += 8) {
    signal.throwIfAborted()
    out.push(...(await Promise.all(items.slice(i, i + 8).map(fn))))
  }
  return out
}

async function list(root, known, signal) {
  const stack = [root],
    paths = [],
    seen = new Set()
  const existing = new Set(known.map((row) => pathKey(row.path)))
  let skipped = 0,
    visited = 0,
    duplicates = 0
  while (stack.length) {
    const dir = stack.pop()
    try {
      if ((await lstat(dir)).isSymbolicLink() || pathKey(await realpath(dir)) !== pathKey(dir)) throw Error()
      const entries = await opendir(dir)
      for await (const e of entries) {
        signal.throwIfAborted()
        if (++visited > 1000000) throw Error('Слишком много объектов. Выберите папку меньшего размера.')
        const path = join(dir, e.name)
        if (e.isSymbolicLink()) {
          skipped++
          continue
        }
        if (e.isDirectory()) {
          stack.push(path)
          continue
        }
        if (!e.isFile() || !music.test(e.name)) continue
        const k = pathKey(path)
        if (existing.has(k) || seen.has(k)) {
          duplicates++
          continue
        }
        seen.add(k)
        paths.push(path)
        if (paths.length > 250000) throw Error('Более 250 000 треков. Выберите вложенную папку.')
      }
    } catch (e) {
      signal.throwIfAborted()
      if (/^Слишком|^Более/.test(e.message)) throw e
      if (dir === root) throw Error('Папка недоступна. Подключите диск и повторите проверку.')
      skipped++
    }
  }
  return { paths: paths.sort(), skipped, duplicates }
}

async function info(path, root) {
  if (!music.test(path) || (root && !inside(root, path))) throw Error('Недопустимый путь')
  const s = await lstat(path, { bigint: true })
  if (!s.isFile() || !s.size || (root && pathKey(await realpath(path)) !== pathKey(path)))
    throw Error('Файл недоступен')
  // A fractional mtimeMs can drift by one ULP on a JSON round trip through Rust.
  return { bytes: Number(s.size), modified: s.mtimeNs.toString() }
}

async function fingerprint(path, signal) {
  const hash = createHash('sha256')
  for await (const chunk of createReadStream(path, { signal, highWaterMark: 256 * 1024 })) hash.update(chunk)
  return hash.digest('hex')
}

// Preserve only explicit chapter markers, never the remaining comment text.
export function tagChapters(common) {
  const comments = Array.isArray(common?.comment) ? common.comment : [common?.comment]
  let text = ''
  for (const item of [...comments.slice(0, 64), common?.description]) {
    const body = item?.text ?? item
    if (typeof body !== 'string' || text.length >= 65536) continue
    text += body.slice(0, 65536 - text.length) + '\n'
  }
  return decodeChapters(text).filter(({ title }) => !/[\\]|:\/\/|\S@\S/.test(title))
}

function catalogTags(common) {
  const tags = {}
  for (const field of ['albumArtist', 'mbReleaseId']) {
    const text = common?.[field]
    if (typeof text === 'string' && text.trim() && text.length <= 512) tags[field] = text.trim()
  }
  for (const field of ['discNumber', 'trackNumber', 'year']) {
    const value = common?.[field]
    if (Number.isSafeInteger(value) && value > 0) tags[field] = value
  }
  if (common?.compilation === true) tags.compilation = true
  const replayGain = readGain(common)
  if (replayGain) tags.replayGain = replayGain
  const chapters = tagChapters(common)
  if (chapters.length) tags.chapters = chapters
  return tags
}

// The renderer can only name opaque keys that are already mounted. Paths stay here.
export async function readCatalogTags(files, keys) {
  if (!Array.isArray(keys) || keys.length > 8) throw Error('Некорректный размер группы файлов')
  const { parseFile } = await import('music-metadata')
  return Promise.all(keys.map(async (key) => {
    if (typeof key !== 'string' || !Object.hasOwn(files, key)) return null
    const path = files[key]
    try {
      const before = await info(path, null)
      const meta = await parseFile(path, { skipCovers: true, duration: false })
      const after = await info(path, null)
      if (before.modified !== after.modified || before.bytes !== after.bytes || files[key] !== path)
        return null
      return catalogTags(meta.common)
    } catch {
      return null
    }
  }))
}

export async function inspectAudio(path, root, data, key, signal, repair = false) {
  const stamp = await info(path, root)
  const digest = await fingerprint(path, signal)
  const record = { path, ...stamp, digest }
  if (!repair) {
    const { parseFile } = await import('music-metadata')
    const meta = await parseFile(path, { duration: true }).catch(() => null)
    signal?.throwIfAborted()
    if (!meta && root) throw Error('Не удалось прочитать файл')
    const common = meta?.common
    let cover = ''
    const pic = common?.picture?.[0]
    if (pic?.data?.length && pic.data.length < 12000000 && /^image\/(jpeg|png|webp)$/.test(pic.format)) {
      const id = 'art-' + createHash('sha256').update(pic.data).digest('hex')
      const target = join(data, id + '.' + pic.format.slice(6))
      try {
        await writeFile(target, pic.data, { flag: 'wx' })
      } catch (e) {
        if (e.code !== 'EEXIST') throw e
      }
      record.art = { key: id, path: target }
      cover = 'nm://app/files/' + id
    }
    record.track = {
      id: 'local-' + key,
      file: key,
      digest,
      title: common?.title || parse(path).name,
      titleFromFile: !common?.title,
      artist: common?.artist || 'Локальный файл',
      album: common?.album,
      ...catalogTags(common),
      ...(common?.genre?.length && { genre: common.genre.join(', ') }),
      ...(common?.bpm && { bpm: common.bpm }),
      ...(common?.mood?.length && { mood: [common.mood].flat().join(', ') }),
      cover,
      seconds: meta?.format.duration || 0,
      format: formatLabel(meta?.format),
      lyrics: common?.lyrics?.[0]?.text,
    }
  }
  if ((await info(path, root)).modified !== stamp.modified) throw Error('Файл изменился')
  return record
}

async function missing(path) {
  try {
    await lstat(path)
    return false
  } catch (e) {
    return e.code === 'ENOENT' || e.code === 'ENOTDIR'
  }
}
function group(rows, key) {
  const map = new Map()
  for (const row of rows) {
    const k = key(row)
    if (!k) continue
    if (!map.has(k)) map.set(k, [])
    map.get(k).push(row)
  }
  return map
}

// An ambiguous match never wins by directory order. Pre-0.7 files lack hashes,
// so name-only matches require individual confirmation.
export async function compareFolder(mode, known, candidates, signal) {
  const relevant = known.filter((row) => music.test(row.path))
  const old = (
    await batchMap(relevant, async (row) => ((await missing(row.path)) ? row : null), signal)
  ).filter(Boolean)
  const byHash = group(old, (x) => x.digest)
  const byName = group(old, (x) => fileName(x.path))
  const onDisk = new Set(known.map((x) => pathKey(x.path)))
  const available = candidates.filter((x) => !onDisk.has(pathKey(x.path)))
  const hashes = group(available, (x) => x.digest)
  const names = group(available, (x) => fileName(x.path))
  let ambiguous = 0
  const proposed = []
  if (mode === 'add') {
    for (const entry of available) {
      if (byHash.has(entry.digest) || byName.get(fileName(entry.path))?.some((x) => !x.digest)) {
        ambiguous++
      } else proposed.push(entry)
    }
  } else {
    const claimed = new Set()
    for (const row of [...old.filter((x) => x.digest), ...old.filter((x) => !x.digest)]) {
      const verified = !!row.digest
      const matches = verified ? hashes.get(row.digest) : names.get(fileName(row.path))
      if (!matches?.length) continue
      const unique = verified ? byHash.get(row.digest) : byName.get(fileName(row.path))
      if (matches.length !== 1 || unique.length !== 1 || claimed.has(matches[0].path)) {
        ambiguous++
        continue
      }
      const candidate = matches[0]
      claimed.add(candidate.path)
      proposed.push({
        ...candidate,
        key: row.key,
        old: row.path,
        verified,
        from: basename(row.path),
        to: basename(candidate.path),
      })
    }
  }
  return { proposed, ambiguous, missing: old.length }
}

export async function folderTask(action, work, data) {
  if (cancelled.has(work.id)) throw Error('Проверка уже запущена')
  const controller = new AbortController()
  const { signal } = controller
  cancelled.set(work.id, controller)
  try {
    if (action === 'list') return await list(work.root, work.known, signal)
    if (action === 'scan') {
      const ensureMounted = async () => {
        if (!(await lstat(work.root).catch(() => null))?.isDirectory())
          throw Error('Папка недоступна. Подключите диск и продолжите проверку.')
      }
      await ensureMounted()
      const records = []
      for (const path of work.paths) {
        signal.throwIfAborted()
        try {
          records.push(
            await inspectAudio(path, work.root, data, randomUUID(), signal, work.mode === 'repair'),
          )
        } catch (e) {
          signal.throwIfAborted()
          if (e.code === 'ENOSPC') throw Error('Освободите место для обложек и продолжите проверку.')
          records.push(null)
        }
      }
      if (records.includes(null)) await ensureMounted()
      return records
    }
    if (action === 'compare') return await compareFolder(work.mode, work.known, work.candidates, signal)
    if (action === 'check') {
      const ok = await batchMap(
        work.proposed,
        async (row) => {
          try {
            const stamp = await info(row.path, work.root)
            return (
              stamp.bytes === row.bytes &&
              stamp.modified === row.modified &&
              (!row.old || ((await missing(row.old)) && (await fingerprint(row.path, signal)) === row.digest))
            )
          } catch {
            return false
          }
        },
        signal,
      )
      if (!ok.every(Boolean))
        throw Error('Файлы изменились после проверки. Отмените задачу и просканируйте папку заново.')
      return true
    }
    throw Error('Неизвестный этап проверки')
  } finally {
    cancelled.delete(work.id)
  }
}
