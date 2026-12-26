import { DatabaseSync } from 'node:sqlite'
import { mkdirSync } from 'node:fs'
import { join } from 'node:path'
import { randomBytes, createHash } from 'node:crypto'
import { check, parseState, ACCOUNT, DEVICE, SESSION, MiB } from './input.mjs'

const DAY = 86400000
const MAX_COPIES = 20
const MAX_SESSIONS = 30
export const SESSION_DURATION = 30 * DAY
export const digest = (value) => createHash('sha256').update(value).digest('hex')
const secret = () => randomBytes(32).toString('base64url')
const id = () => randomBytes(16).toString('hex')
const blank = JSON.stringify({ playlists: [], queue: [], position: 0, time: 0 })
const unauthorized = () => check(false, 401, 'unauthorized', 'Войдите через Яндекс заново.')
const missing = () => check(false, 404, 'missing', 'Запись не найдена.')
export const capacity = () => check(false, 507, 'quota', 'Недостаточно места в облаке.')
const conflict = () =>
  check(
    false,
    409,
    'conflict',
    'Профиль изменён на другом устройстве. Сохраните локальные изменения и запросите актуальную версию.',
  )

// A file can be missing locally and still be required by a previous backup.
// pending is never downloadable. Archived blobs count towards both quotas.
export class Store {
  constructor({
    dir,
    now = Date.now,
    quota = 20 * 1024 * MiB,
    limit = 100 * 1024 * MiB,
    maxState = 64 * MiB,
    maxFiles = 250000,
  }) {
    mkdirSync(dir, { recursive: true, mode: 0o700 })
    this.now = now
    this.quota = quota
    this.limit = limit
    this.maxState = maxState
    this.maxFiles = maxFiles
    this.dir = dir
    const db = new DatabaseSync(join(dir, 'cloud.sqlite3'))
    this.db = db
    db.exec(
      'PRAGMA busy_timeout=5000; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF;',
    )
    db.exec('BEGIN IMMEDIATE')
    try {
      check(
        db.prepare('PRAGMA user_version').get().user_version <= 1,
        500,
        'schema',
        'Нужна более новая версия сервера.',
      )
      db.exec(`
        CREATE TABLE IF NOT EXISTS invites(
          id TEXT PRIMARY KEY, hash TEXT UNIQUE NOT NULL, bound TEXT, expires INTEGER NOT NULL,
          used TEXT, cancelled INTEGER NOT NULL DEFAULT 0
        ) STRICT;
        CREATE TABLE IF NOT EXISTS users(
          uid TEXT PRIMARY KEY,name TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1
        ) STRICT;
        CREATE TABLE IF NOT EXISTS sessions(
          device TEXT PRIMARY KEY,uid TEXT REFERENCES users(uid), hash TEXT UNIQUE NOT NULL,
          name TEXT NOT NULL, expires INTEGER NOT NULL, seen INTEGER NOT NULL
        ) STRICT;
        CREATE INDEX IF NOT EXISTS devices ON sessions(uid,expires);
        CREATE TABLE IF NOT EXISTS profiles(
          uid TEXT PRIMARY KEY REFERENCES users(uid),revision INTEGER NOT NULL,data TEXT NOT NULL
        ) STRICT;
        CREATE TABLE IF NOT EXISTS files(
          uid TEXT NOT NULL REFERENCES users(uid),id TEXT NOT NULL,size INTEGER NOT NULL,
          written INTEGER NOT NULL DEFAULT 0,status TEXT NOT NULL DEFAULT 'pending',
          title TEXT NOT NULL,artist TEXT NOT NULL,seconds REAL NOT NULL, type TEXT,
          touched INTEGER NOT NULL,PRIMARY KEY(uid,id)
        ) STRICT;
        CREATE INDEX IF NOT EXISTS stale_files ON files(status,touched);
        -- Reserving each new file must not scan the whole library. A disabled
        -- account, an unfinished transfer and a retained copy still use space.
        CREATE TABLE IF NOT EXISTS usage(
          uid TEXT PRIMARY KEY, n INTEGER NOT NULL, bytes INTEGER NOT NULL
        ) STRICT;
        INSERT OR IGNORE INTO usage SELECT uid,count(*),sum(size) FROM files GROUP BY uid;
        INSERT OR IGNORE INTO usage SELECT '*',count(*),coalesce(sum(size),0) FROM files;
        CREATE TRIGGER IF NOT EXISTS add_usage AFTER INSERT ON files BEGIN
          INSERT INTO usage VALUES(NEW.uid,1,NEW.size)
            ON CONFLICT(uid) DO UPDATE SET n=n+1,bytes=bytes+NEW.size;
          UPDATE usage SET n=n+1,bytes=bytes+NEW.size WHERE uid='*';
        END;
        CREATE TRIGGER IF NOT EXISTS remove_usage AFTER DELETE ON files BEGIN
          UPDATE usage SET n=n-1,bytes=bytes-OLD.size WHERE uid IN(OLD.uid,'*');
        END;
        CREATE TABLE IF NOT EXISTS snapshots(
          uid TEXT NOT NULL REFERENCES users(uid), id TEXT NOT NULL, created INTEGER NOT NULL,
          revision INTEGER NOT NULL,data TEXT NOT NULL, automatic INTEGER NOT NULL,
          PRIMARY KEY(uid,id)
        ) STRICT;
        CREATE TABLE IF NOT EXISTS retained(
          uid TEXT NOT NULL,snapshot TEXT NOT NULL,file TEXT NOT NULL,
          PRIMARY KEY(uid,snapshot,file),
          FOREIGN KEY(uid,snapshot) REFERENCES snapshots(uid,id) ON DELETE CASCADE,
          FOREIGN KEY(uid,file) REFERENCES files(uid,id)
        ) STRICT;
        CREATE INDEX IF NOT EXISTS by_file ON retained(uid,file);
        CREATE TABLE IF NOT EXISTS commands(
          id TEXT PRIMARY KEY, issuer TEXT NOT NULL REFERENCES sessions(device) ON DELETE CASCADE,
          target TEXT NOT NULL REFERENCES sessions(device) ON DELETE CASCADE,
          action TEXT NOT NULL,created INTEGER NOT NULL
        ) STRICT;
        CREATE INDEX IF NOT EXISTS by_target ON commands(target,created);
        PRAGMA user_version=1;
        COMMIT;
`)
    } catch (e) {
      db.exec('ROLLBACK')
      db.close()
      throw e
    }
  }
  close() {
    this.db.close()
  }
  stmt(sql) {
    return this.db.prepare(sql)
  }
  transaction(fn) {
    this.db.exec('BEGIN IMMEDIATE')
    try {
      const result = fn()
      this.db.exec('COMMIT')
      return result
    } catch (e) {
      this.db.exec('ROLLBACK')
      throw e
    }
  }

  invite({ bound = null, hours = 24 } = {}) {
    check(bound === null || (typeof bound === 'string' && ACCOUNT.test(bound)))
    check(Number.isSafeInteger(hours) && hours > 0 && hours <= 720)
    const result = { id: id(), code: secret(), expires: this.now() + hours * 3600000 }
    this.stmt('INSERT INTO invites(id,hash,bound,expires) VALUES(?,?,?,?)').run(
      result.id,
      digest(result.code),
      bound,
      result.expires,
    )
    return result
  }
  cancel(inviteId) {
    check(DEVICE.test(inviteId))
    if (
      !this.stmt('UPDATE invites SET cancelled=1 WHERE id=? AND cancelled=0 AND used IS NULL').run(inviteId)
        .changes
    )
      missing()
  }
  access(uid, enabled) {
    check(ACCOUNT.test(uid))
    this.transaction(() => {
      if (!this.stmt('UPDATE users SET enabled=? WHERE uid=?').run(Number(enabled), uid).changes) missing()
      if (!enabled) this.stmt('DELETE FROM sessions WHERE uid=?').run(uid)
    })
  }
  needsInvite(uid) {
    const row = this.stmt('SELECT enabled FROM users WHERE uid=?').get(uid)
    check(!row || row.enabled, 403, 'disabled', 'Доступ к облаку отключён.')
    return !row
  }
  activate(account, deviceName, invite) {
    const uid = account.id
    check(typeof uid === 'string' && ACCOUNT.test(uid))
    return this.transaction(() => {
      if (this.needsInvite(uid)) {
        const valid = this.stmt(
          'UPDATE invites SET used=? WHERE hash=? AND used IS NULL AND expires>? AND cancelled=0 AND (bound IS NULL OR bound=?)',
        ).run(uid, digest(invite ?? ''), this.now(), uid)
        check(
          valid.changes === 1,
          403,
          'invite_invalid',
          'Приглашение недействительно для этого аккаунта или истекло.',
        )
        this.stmt('INSERT INTO users(uid,name) VALUES(?,?)').run(uid, account.name)
        this.stmt('INSERT INTO profiles VALUES(?,0,?)').run(uid, blank)
      } else {
        this.stmt('UPDATE users SET name=? WHERE uid=?').run(account.name, uid)
      }
      this.stmt('DELETE FROM sessions WHERE expires<=?').run(this.now())
      check(
        this.stmt('SELECT count(*) n FROM sessions WHERE uid=?').get(uid).n < MAX_SESSIONS,
        409,
        'devices',
        'Отключите одно из прежних устройств.',
      )
      const token = secret(),
        deviceId = id()
      this.stmt('INSERT INTO sessions VALUES(?,?,?,?,?,?)').run(
        deviceId,
        uid,
        digest(token),
        deviceName,
        this.now() + SESSION_DURATION,
        this.now(),
      )
      return { state: 'ready', account, token, deviceId }
    })
  }
  auth(token) {
    if (typeof token !== 'string' || !SESSION.test(token)) unauthorized()
    const info = this.stmt(
      'SELECT s.uid,s.device,s.seen,u.name FROM sessions s JOIN users u ON s.uid=u.uid WHERE s.hash=? AND u.enabled AND s.expires>?',
    ).get(digest(token), this.now())
    if (!info) unauthorized()
    if (this.now() - info.seen >= 5000)
      this.stmt('UPDATE sessions SET seen=? WHERE device=?').run(this.now(), info.device)
    return info
  }
  me({ uid, device, name }) {
    const devices = this.stmt(
      'SELECT device AS id,name,seen AS lastSeen FROM sessions WHERE uid=? AND expires>? ORDER BY seen DESC',
    ).all(uid, this.now())
    return { account: { id: uid, name }, deviceId: device, devices }
  }
  revoke(uid, deviceId) {
    if (!this.stmt('DELETE FROM sessions WHERE uid=? AND device=?').run(uid, deviceId).changes) missing()
    return { ok: true }
  }

  profile(uid) {
    const p = this.stmt('SELECT revision,data FROM profiles WHERE uid=?').get(uid)
    return { revision: p.revision, data: JSON.parse(p.data) }
  }
  saveProfile(uid, revision, data) {
    check(Number.isSafeInteger(revision) && revision >= 0)
    const ready = new Set(
      this.stmt("SELECT id FROM files WHERE uid=? AND status='ready'")
        .all(uid)
        .map((row) => row.id),
    )
    const normalized = parseState(data, ready)
    check(Buffer.byteLength(normalized) <= this.maxState, 413, 'too_large', 'Превышен размер профиля.')
    const result = this.stmt('UPDATE profiles SET revision=revision+1,data=? WHERE uid=? AND revision=?').run(
      normalized,
      uid,
      revision,
    )
    if (!result.changes) {
      const latest = this.stmt('SELECT revision,data FROM profiles WHERE uid=?').get(uid)
      if (latest.revision !== revision + 1 || latest.data !== normalized) conflict()
    }
    return { revision: revision + 1, data: JSON.parse(normalized) }
  }
  backups(uid) {
    const backups = this.stmt(
      'SELECT id,created AS createdAt,revision,automatic FROM snapshots WHERE uid=? ORDER BY created DESC,rowid DESC',
    ).all(uid)
    return { backups: backups.map((item) => ({ ...item, automatic: Boolean(item.automatic) })) }
  }
  snapshot(uid, automatic = false) {
    const latest = this.stmt('SELECT revision FROM profiles WHERE uid=?').get(uid)
    const count = this.stmt('SELECT COUNT(*) AS n FROM snapshots WHERE uid=?').get(uid).n
    check(count < MAX_COPIES, 409, 'backup_limit', 'Не больше 20 копий. Удалите ненужную копию.')
    const result = { id: id(), createdAt: this.now(), revision: latest.revision, automatic }
    this.stmt('INSERT INTO snapshots SELECT uid,?,?,revision,data,? FROM profiles WHERE uid=?').run(
      result.id,
      result.createdAt,
      Number(automatic),
      uid,
    )
    this.stmt("INSERT INTO retained SELECT uid,?,id FROM files WHERE uid=? AND status='ready'").run(
      result.id,
      uid,
    )
    return result
  }
  restore(uid, backupId, revision) {
    return this.transaction(() => {
      const previous = this.stmt('SELECT revision FROM profiles WHERE uid=?').get(uid)
      if (previous.revision !== revision) conflict()
      const copy = this.stmt('SELECT data FROM snapshots WHERE uid=? AND id=?').get(uid, backupId)
      if (!copy) missing()
      const before = this.snapshot(uid, true)
      this.stmt(
        "UPDATE files SET status=CASE WHEN id IN (SELECT file FROM retained WHERE uid=? AND snapshot=?) THEN 'ready' ELSE 'archived' END WHERE uid=? AND status!='pending'",
      ).run(uid, backupId, uid)
      this.stmt('UPDATE profiles SET data=?,revision=revision+1 WHERE uid=?').run(copy.data, uid)
      return { revision: revision + 1, data: JSON.parse(copy.data), before }
    })
  }
  removeCopy(uid, backupId) {
    if (!this.stmt('DELETE FROM snapshots WHERE uid=? AND id=?').run(uid, backupId).changes) missing()
    return { ok: true }
  }
  files(uid) {
    return {
      files: this.stmt(
        "SELECT id,size,type,title,artist,seconds FROM files WHERE uid=? AND status='ready' ORDER BY rowid",
      ).all(uid),
    }
  }
  file(uid, fileId) {
    return this.stmt('SELECT status,size,written AS offset,type FROM files WHERE uid=? AND id=?').get(
      uid,
      fileId,
    )
  }
  reserve(uid, item) {
    return this.transaction(() => {
      const existing = this.file(uid, item.id)
      if (existing) {
        check(existing.size === item.size, 409, 'size', 'Не совпадает размер файла.')
        // Archived material can only be made active using the matching content ID.
        if (existing.status === 'archived')
          this.stmt("UPDATE files SET status='ready' WHERE uid=? AND id=?").run(uid, item.id)
        return { offset: existing.offset, complete: existing.status !== 'pending' }
      }
      const read = this.stmt('SELECT n,bytes FROM usage WHERE uid=?')
      const totals = read.get(uid) ?? { n: 0, bytes: 0 }
      if (totals.n >= this.maxFiles || totals.bytes + item.size > this.quota) capacity()
      if (read.get('*').bytes + item.size > this.limit) capacity()
      this.stmt('INSERT INTO files(uid,id,size,title,artist,seconds,touched) VALUES(?,?,?,?,?,?,?)').run(
        uid,
        item.id,
        item.size,
        item.title,
        item.artist,
        item.seconds,
        this.now(),
      )
      return { offset: 0, complete: false }
    })
  }
  checkpoint(token, fileId, offset, next, type) {
    return this.transaction(() => {
      const { uid } = this.auth(token)
      const committed = this.stmt(
        "UPDATE files SET written=?,touched=?,status=?,type=? WHERE uid=? AND id=? AND written=? AND status='pending'",
      ).run(next, this.now(), type ? 'ready' : 'pending', type ?? null, uid, fileId, offset)
      check(committed.changes, 409, 'offset', 'Повторите запрос на начало передачи.')
      return { offset: next, complete: !!type }
    })
  }
  archive(uid, fileId) {
    return this.transaction(() => {
      const file = this.file(uid, fileId)
      if (!file || file.status !== 'ready') missing()
      const data = this.profile(uid).data
      const used = (t) => t.fileId === fileId
      check(
        !data.queue.some(used) && !data.playlists.some((p) => p.tracks.some(used)),
        409,
        'file_used',
        'Сначала уберите трек из очереди и плейлистов.',
      )
      this.stmt("UPDATE files SET status='archived' WHERE uid=? AND id=?").run(uid, fileId)
      return { ok: true }
    })
  }

  command({ uid, device }, target, action) {
    check(
      typeof target === 'string' &&
        DEVICE.test(target) &&
        ['play', 'pause', 'next', 'previous'].includes(action),
    )
    return this.transaction(() => {
      const now = this.now()
      this.stmt('DELETE FROM commands WHERE created<=?').run(now - 30000)
      const remote = this.stmt('SELECT seen FROM sessions WHERE uid=? AND device=? AND expires>?').get(
        uid,
        target,
        now,
      )
      check(remote && remote.seen > now - 90000, 409, 'offline', 'Устройство недоступно.')
      check(
        this.stmt('SELECT count(*) n FROM commands WHERE target=?').get(target).n < 32,
        429,
        'queue',
        'Слишком много команд.',
      )
      const key = id()
      this.stmt('INSERT INTO commands VALUES(?,?,?,?,?)').run(key, device, target, action, now)
      return { id: key }
    })
  }
  take({ uid, device }) {
    return this.transaction(() => {
      const commands = this.stmt(
        'SELECT c.id,c.action,c.created AS createdAt FROM commands c JOIN sessions s ON s.device=c.issuer WHERE s.uid=? AND c.target=? AND s.expires>? AND c.created>? ORDER BY c.rowid',
      ).all(uid, device, this.now(), this.now() - 30000)
      this.stmt('DELETE FROM commands WHERE target=?').run(device)
      return { commands }
    })
  }
}
