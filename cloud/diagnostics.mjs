import { DatabaseSync } from 'node:sqlite'
import { statfsSync } from 'node:fs'
import { join } from 'node:path'
import { check } from './input.mjs'

const corrupt = (valid) => check(valid, 500, 'corrupt', 'Проверьте целостность базы и резервную копию.')
const database = (dir) => join(dir, 'cloud.sqlite3')

// Opening Store here would create or migrate a database at an incorrect path.
export function readDatabase(dir, fn) {
  const db = new DatabaseSync(database(dir), { readOnly: true })
  try {
    db.exec('PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; PRAGMA busy_timeout=5000; BEGIN')
    corrupt(db.prepare('PRAGMA user_version').get().user_version === 1)
    return fn(db)
  } finally {
    db.close()
  }
}

export function checkDatabase(db) {
  corrupt(db.prepare('PRAGMA quick_check').get().quick_check === 'ok')
  corrupt(!db.prepare('PRAGMA foreign_key_check').get())
  return { ok: true }
}

export function status({ dir, limit, freeReserve, maxState }) {
  return readDatabase(dir, (db) => {
    const now = Date.now()
    const { bavail, bsize } = statfsSync(dir)
    const freeBytes = bavail * bsize
    const { ready, archived, pending, allocatedBytes, writtenBytes } = db.prepare(`
      SELECT count(*) FILTER(WHERE status='ready') ready,
        count(*) FILTER(WHERE status='archived') archived,
        count(*) FILTER(WHERE status='pending') pending,
        coalesce(sum(size),0) allocatedBytes, coalesce(sum(written),0) writtenBytes
      FROM files`).get()
    const { n, bytes } = db.prepare("SELECT n,bytes FROM usage WHERE uid='*'").get()
    const alerts = []
    if (freeBytes < freeReserve + 2 * maxState) alerts.push('storage_reserve')
    if (allocatedBytes >= limit) alerts.push('audio_capacity')
    if (bytes !== allocatedBytes || n !== ready + archived + pending) alerts.push('usage_mismatch')
    if (db.prepare('SELECT 1 FROM users LEFT JOIN profiles USING(uid) WHERE profiles.uid IS NULL LIMIT 1').get())
      alerts.push('missing_profile')
    return {
      ok: !alerts.length,
      alerts,
      checkedAt: new Date(now).toISOString(),
      accounts: db.prepare('SELECT count(*) n FROM users').get().n,
      activeSessions: db.prepare('SELECT count(*) n FROM sessions WHERE expires>?').get(now).n,
      snapshots: db.prepare('SELECT count(*) n FROM snapshots').get().n,
      files: { ready, archived, pending },
      storage: {
        allocatedBytes,
        writtenBytes,
        limitBytes: limit,
        freeBytes,
        reserveBytes: freeReserve,
        remainingQuotaBytes: Math.max(0, limit - allocatedBytes),
      },
    }
  })
}
