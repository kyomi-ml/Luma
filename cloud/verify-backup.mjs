import { constants, createReadStream, createWriteStream } from 'node:fs'
import { copyFile, lstat, mkdir, mkdtemp, realpath, rm, statfs } from 'node:fs/promises'
import { createHash } from 'node:crypto'
import { basename, dirname, isAbsolute, join, relative, resolve, sep } from 'node:path'
import { tmpdir } from 'node:os'
import { pipeline } from 'node:stream/promises'
import { Store } from './store.mjs'
import { checkDatabase, readDatabase } from './diagnostics.mjs'
import { ACCOUNT, DIGEST, check, parseState } from './input.mjs'

const valid = (ok) => check(ok, 500, 'backup', 'Проверьте согласованность базы, снимков и файлов в копии.')
function within(parent, path) {
  const part = relative(parent, path)
  return !isAbsolute(part) && part !== '..' && !part.startsWith('..' + sep)
}
async function room(dir, bytes) {
  const disk = await statfs(dir)
  check(disk.bsize * disk.bavail >= bytes, 507, 'space', 'Освободите место в каталоге временных файлов.')
}
async function fingerprint(path) {
  const info = await lstat(path, { throwIfNoEntry: false }).catch((error) => {
    if (error.code !== 'ENOENT') throw error
  })
  if (!info) return null
  valid(info.isFile())
  return [info.size, info.mtimeMs]
}

async function materialize(source, dir, file, signal) {
  const { uid, id, status, size, written } = file
  valid(ACCOUNT.test(uid) && DIGEST.test(id))
  valid(size > 0 && size <= 1024 ** 3 && written >= 0 && written <= size)
  if (status === 'pending') {
    valid(written < size)
    if (!written) return
  } else valid(['archived', 'ready'].includes(status) && written === size)

  const path = join(source, 'audio', uid, id)
  const info = await lstat(path)
  valid(info.isFile() && (await realpath(path)) === path)
  valid(status === 'pending' ? info.size >= written : info.size === size)
  const target = join(dir, 'audio', uid, id)
  await mkdir(dirname(target), { recursive: true, mode: 0o700 })
  await pipeline(
    createReadStream(path, { end: written - 1 }),
    createWriteStream(target, { flags: 'wx', mode: 0o600 }),
    { signal },
  )
  valid((await lstat(target)).size === written)
  if (status !== 'pending') {
    const hash = createHash('sha256')
    for await (const part of createReadStream(target, { signal })) hash.update(part)
    valid(hash.digest('hex') === id)
  }
}

function inspect(db) {
  checkDatabase(db)
  const total = db.prepare('SELECT count(*) n,coalesce(sum(size),0) bytes,coalesce(sum(written),0) written FROM files').get()
  const usage = db.prepare("SELECT n,bytes FROM usage WHERE uid='*'").get()
  valid(usage && usage.n === total.n && usage.bytes === total.bytes)
  valid(!db.prepare('SELECT 1 FROM users LEFT JOIN profiles USING(uid) WHERE profiles.uid IS NULL LIMIT 1').get())
  valid(!db.prepare(`
    SELECT 1 FROM files f LEFT JOIN usage u ON u.uid=f.uid
    GROUP BY f.uid HAVING u.uid IS NULL OR count(*)!=u.n OR sum(f.size)!=u.bytes LIMIT 1`).get())
  return total.written
}

function verifyProfiles(store, signal) {
  let snapshots = 0, restoredProfiles = 0
  const files = store.stmt("SELECT id FROM files WHERE uid=? AND status='ready'")
  const retained = store.stmt('SELECT file FROM retained WHERE uid=? AND snapshot=?')
  const stored = store.stmt('SELECT data FROM snapshots WHERE uid=? AND id=?')
  const ready = (uid) => new Set(files.all(uid).map((file) => file.id))
  for (const { uid } of store.stmt('SELECT uid FROM profiles').all()) {
    signal.throwIfAborted()
    valid(ACCOUNT.test(uid))
    const profile = store.profile(uid)
    parseState(profile.data, ready(uid))
    const { backups } = store.backups(uid)
    for (const backup of backups) {
      const row = stored.get(uid, backup.id)
      const media = new Set(retained.all(uid, backup.id).map((ref) => ref.file))
      parseState(JSON.parse(row.data), media)
      snapshots++
    }
    if (!backups.length) continue
    // Exercise the same transactional restore as the API, only on the private
    // scratch copy. Free one slot there for its automatic safety snapshot.
    if (backups.length === 20) store.removeCopy(uid, backups.at(-1).id)
    const selection = backups[0].id
    const expected = stored.get(uid, selection).data
    const restored = store.restore(uid, selection, profile.revision)
    valid(restored.revision === profile.revision + 1)
    valid(parseState(store.profile(uid).data, ready(uid)) === expected)
    valid(store.stmt('SELECT revision FROM snapshots WHERE uid=? AND id=?').get(uid, restored.before.id)
      .revision === profile.revision)
    restoredProfiles++
  }
  checkDatabase(store.db)
  return { snapshots, restoredProfiles }
}

async function drill(source, dir, settings, signal) {
  const began = performance.now()
  const paths = ['cloud.sqlite3', 'cloud.sqlite3-wal']
  const stamps = () => Promise.all(paths.map((name) => fingerprint(join(source, name))))
  const before = await stamps()
  valid(before[0]?.[0] > 0)
  const dbBytes = before.reduce((n, file) => n + (file?.[0] || 0), 0)
  await room(dir, dbBytes + settings.freeReserve)
  for (const [i, name] of paths.entries()) {
    signal.throwIfAborted()
    if (before[i]) await copyFile(join(source, name), join(dir, name), constants.COPYFILE_EXCL)
  }
  // SQLite rebuilds the shared-memory index on the copy. Never open the
  // source database with SQLite, even for WAL recovery or schema checks.
  const mediaBytes = readDatabase(dir, inspect)
  await room(dir, mediaBytes + settings.freeReserve + dbBytes + 2 * settings.maxState)
  const store = new Store({ dir })
  try {
    let verifiedFiles = 0, verifiedBytes = 0, pendingBytes = 0
    for (const file of store.stmt('SELECT uid,id,size,written,status FROM files').iterate()) {
      signal.throwIfAborted()
      await materialize(source, dir, file, signal)
      if (file.status === 'pending') pendingBytes += file.written
      else {
        verifiedFiles++
        verifiedBytes += file.written
      }
    }
    const result = verifyProfiles(store, signal)
    valid(JSON.stringify(before) === JSON.stringify(await stamps()))
    return {
      ok: true, ...result, verifiedFiles, verifiedBytes, pendingBytes,
      elapsedMs: Math.round(performance.now() - began),
    }
  } finally {
    store.close()
  }
}

export async function verifyBackup(settings, path) {
  const source = await realpath(path)
  const parent = await realpath(tmpdir())
  const live = await realpath(settings.dir).catch((error) => {
    if (error.code === 'ENOENT') return resolve(settings.dir)
    throw error
  })
  check(!within(live, source) && !within(source, live) && !within(source, parent) && !within(live, parent),
    400, 'backup_path', 'Используйте отдельную остановленную копию и временный каталог за её пределами.')
  const dir = await mkdtemp(join(parent, 'noctlume-restore-'))
  const controller = new AbortController()
  const stop = () => controller.abort()
  process.once('SIGINT', stop)
  process.once('SIGTERM', stop)
  try {
    return await drill(source, dir, settings, controller.signal)
  } finally {
    process.off('SIGINT', stop)
    process.off('SIGTERM', stop)
    const actual = await realpath(dir)
    valid(actual === dir && dirname(actual) === parent && basename(actual).startsWith('noctlume-restore-'))
    await rm(actual, { recursive: true, force: true, maxRetries: 3 })
  }
}
