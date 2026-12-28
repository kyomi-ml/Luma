import { createHash, randomUUID } from 'node:crypto'
import { lstat, mkdir, readFile, rename, unlink, writeFile } from 'node:fs/promises'
import { isAbsolute, join, resolve } from 'node:path'
import { setTimeout as wait } from 'node:timers/promises'
import { filenameTitle, mediaLine, mediaText } from '../src/mediaState.mjs'

const names = ['lyrics.txt', 'now-playing.txt', 'now-playing.json']
const owner = '.luma-widget-v1.json'
const failure = () => Error('Не удалось обновить файлы виджетов Luma')
const digest = (data) => createHash('sha256').update(data).digest('hex')

function snapshot(value) {
  if (!value || value.private || filenameTitle(value)) return null
  const { status, duration, position, rate } = value
  const title = mediaText(value.title)
  if (!title || !['playing', 'paused'].includes(status)) return null
  if (![duration, position, rate].every(Number.isFinite) || duration < 0 || position < 0 || rate <= 0 || rate > 8)
    return null
  return {
    version: 1,
    player: 'Luma',
    status,
    title,
    artist: mediaText(value.artist),
    album: mediaText(value.album),
    position: duration ? Math.min(position, duration) : position,
    duration,
    rate,
    line: status === 'playing' ? mediaLine(value.line) : '',
    updatedAt: Date.now(),
  }
}

async function stat(path) {
  try {
    return await lstat(path)
  } catch (e) {
    if (e.code !== 'ENOENT') throw e
    return null
  }
}

async function atomic(path, text, stamp = randomUUID()) {
  const temp = path + '.' + stamp + '.tmp'
  try {
    await writeFile(temp, text, { flag: 'wx', mode: 0o600 })
    await rename(temp, path)
  } catch (e) {
    if (e.code !== 'EEXIST') await unlink(temp).catch(() => {})
    throw e
  }
}

async function owned(path, allowed, publishing) {
  const entry = await stat(path)
  if (!entry) return null
  const hash = entry.isFile() && entry.nlink === 1 && entry.size <= 8192
    ? digest(await readFile(path)) : null
  if (hash && Array.isArray(allowed) && allowed.includes(hash)) return hash
  if (publishing) throw failure()
  return null
}

// The directory can already contain the user's files. Only replace or remove
// an output if its exact bytes still match a publication we own. Record both
// generations before renaming so a restart can clean up an interrupted update.
async function commit(folder, track) {
  let directory = await stat(folder)
  if (!directory) {
    if (!track) return null
    await mkdir(folder, { mode: 0o700 })
    directory = await lstat(folder)
  }
  if (!directory.isDirectory() || directory.isSymbolicLink()) {
    if (!track) return null
    throw failure()
  }
  const marker = join(folder, owner)
  const info = await stat(marker)
  let hashes = {}, priorStamp
  if (info) {
    if (!info.isFile() || info.nlink !== 1 || info.size > 2048) throw failure()
    const saved = JSON.parse(await readFile(marker, 'utf8'))
    if (saved?.format !== 'Luma widget v1' || !saved.hashes || !/^[a-f0-9-]{36}$/.test(saved.stamp)) throw failure()
    hashes = saved.hashes
    priorStamp = saved.stamp
  } else if (!track) return null

  const previous = {}
  let blocked
  for (const name of names) {
    const path = join(folder, name)
    const staged = path + '.' + priorStamp + '.tmp'
    try {
      if (priorStamp && await owned(staged, hashes[name], track)) await unlink(staged)
      const hash = await owned(path, hashes[name], track)
      if (!hash) continue
      if (!track) await unlink(path)
      else previous[name] = hash
    } catch (error) {
      // One viewer may hold a Windows file lock. Revoke the other outputs
      // independently and retain the ownership record for the retry.
      if (track) throw error
      blocked = error
    }
  }
  if (blocked) throw blocked
  if (!track) {
    await unlink(marker)
    return null
  }
  const content = {
    'lyrics.txt': track.line,
    'now-playing.txt': [track.artist, track.title].filter(Boolean).join(' — '),
    'now-playing.json': JSON.stringify(track),
  }
  const next = Object.fromEntries(names.map((name) => [name, digest(content[name])]))
  const allowed = Object.fromEntries(names.map((name) => [name, [previous[name], next[name]].filter(Boolean)]))
  const stamp = randomUUID()
  await atomic(marker, JSON.stringify({ format: 'Luma widget v1', stamp, hashes: allowed }))
  for (const name of names) {
    const path = join(folder, name)
    if (previous[name] !== next[name]) await atomic(path, content[name], stamp)
  }
  return { folder }
}

export function widgetFiles(profile, local = process.env.LOCALAPPDATA, ttl = 12000) {
  // An isolated host must never touch a different installation's live files.
  const scoped = local && isAbsolute(local) && resolve(profile) === join(local, 'nosociety-music', 'profile', 'v5')
  const folder = scoped && join(local, 'Luma')
  let pending = Promise.resolve(), timer, revision = 0, closed = false
  function update(value) {
    clearTimeout(timer)
    const track = !closed && snapshot(value)
    const current = ++revision
    if (track) timer = setTimeout(() => update(null).catch(() => {}), ttl).unref()
    const task = pending.then(async () => {
      if (track && current !== revision) return null
      if (!folder) {
        if (track) throw failure()
        return null
      }
      try {
        return await commit(folder, track)
      } catch (error) {
        if (['EBUSY', 'EPERM', 'EACCES'].includes(error.code)) await wait(100)
        const cleared = await commit(folder, null).then(() => true, () => false)
        if (cleared && !track) return null
        throw failure()
      }
    })
    pending = task.catch(() => {})
    return task
  }
  // Reclaim stale publications after a crash, without creating files at startup.
  update(null).catch(() => {})
  return {
    update,
    close() {
      closed = true
      return update(null)
    },
  }
}
