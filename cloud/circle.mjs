import { createHash, randomBytes } from 'node:crypto'
import { check, fields, text } from './input.mjs'

// A link to one invited contact is the unit of permission. Publications are
// independent snapshots of catalogue IDs. Files and listening events have no
// representation here. Deleting a contact removes all its grants and messages.
const id = () => randomBytes(16).toString('hex')
const digest = (value) => createHash('sha256').update(value).digest('hex')
const missing = () => check(false, 404, 'missing', 'Нет доступа или запись удалена.')
const limit = (ok) => check(ok, 409, 'capacity', 'Достигнут лимит. Удалите ненужные записи.')
const duplicate = () => check(false, 409, 'duplicate', 'Запрос уже обработан. Обновите список.')
const validId = (value) => typeof value === 'string' && /^[a-f0-9]{32}$/.test(value)
const short = (value, n) => {
  const clean = text(value, n, true).trim().normalize('NFC')
  check(
    !/[\u202a-\u202e\u2066-\u2069]/u.test(clean) &&
      !/(?:https?:\/\/|file:|[a-z]:\\|\\\\|nm:\/\/)/i.test(clean),
  )
  return clean
}
const duration = 15 * 60 * 1000
export function contacts(store) {
  store.transaction(() =>
    store.db.exec(`
    CREATE TABLE IF NOT EXISTS friend_invites(
      owner TEXT PRIMARY KEY REFERENCES users(uid), hash TEXT NOT NULL UNIQUE, expires INTEGER NOT NULL
    ) STRICT;
    CREATE TABLE IF NOT EXISTS friendships(
      id TEXT PRIMARY KEY, first TEXT NOT NULL REFERENCES users(uid), second TEXT NOT NULL REFERENCES users(uid),
      owner TEXT NOT NULL REFERENCES users(uid), active INTEGER NOT NULL, created INTEGER NOT NULL,
      UNIQUE(first,second), CHECK(first<second), CHECK(owner=first OR owner=second)
    ) STRICT;
    CREATE INDEX IF NOT EXISTS friend_by_user ON friendships(second,active);
    CREATE TABLE IF NOT EXISTS friend_posts(
      id TEXT PRIMARY KEY, pair TEXT NOT NULL REFERENCES friendships(id) ON DELETE CASCADE,
      author TEXT NOT NULL REFERENCES users(uid), kind TEXT NOT NULL, title TEXT NOT NULL,
      tracks TEXT NOT NULL, discussion INTEGER NOT NULL, hidden INTEGER NOT NULL DEFAULT 0, created INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX IF NOT EXISTS post_by_pair ON friend_posts(pair,created);
    CREATE INDEX IF NOT EXISTS post_by_owner ON friend_posts(author,created);
    CREATE TABLE IF NOT EXISTS friend_comments(
      id TEXT PRIMARY KEY, post TEXT NOT NULL REFERENCES friend_posts(id) ON DELETE CASCADE,
      author TEXT NOT NULL REFERENCES users(uid), position INTEGER NOT NULL, at INTEGER NOT NULL,
      message TEXT NOT NULL, created INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX IF NOT EXISTS thread_by_post ON friend_comments(post,created);
    CREATE TRIGGER IF NOT EXISTS clear_friend_access AFTER UPDATE OF enabled ON users
    WHEN NEW.enabled=0 BEGIN
      DELETE FROM friend_invites WHERE owner=NEW.uid;
      DELETE FROM friendships WHERE first=NEW.uid OR second=NEW.uid;
    END;
  `),
  )
  const stmt = (sql) => store.stmt(sql)
  function action(uid, q) {
    const now = store.now()
    const schema = (...keys) => fields(q, ['action', ...keys])
    const pair = (key) => {
      check(validId(key))
      const row = stmt(`SELECT f.*, u.name FROM friendships f
        JOIN users u ON u.uid=CASE WHEN f.first=? THEN f.second ELSE f.first END AND u.enabled=1
        WHERE f.id=? AND ? IN(f.first,f.second)`).get(uid, key, uid)
      if (!row) missing()
      return row
    }
    const post = (key) => {
      check(validId(key))
      const row = stmt('SELECT * FROM friend_posts WHERE id=?').get(key)
      if (!row || (row.hidden && row.author !== uid) || !pair(row.pair).active) missing()
      return row
    }
    const quota = (who) =>
      limit(stmt('SELECT count(*) n FROM friendships WHERE ? IN(first,second)').get(who).n < 48)
    switch (q.action) {
      case 'list': {
        schema()
        const people = stmt(`SELECT f.id,u.name, f.active, f.owner=? AS incoming
          FROM friendships f JOIN users u ON u.uid=CASE WHEN f.first=? THEN f.second ELSE f.first END
          WHERE ? IN(f.first,f.second) AND u.enabled=1 ORDER BY f.active,u.name,f.id`).all(uid, uid, uid)
        const posts = stmt(`SELECT p.id,p.pair,p.kind,p.title,p.created,p.author=? AS own,
          p.discussion,json_array_length(p.tracks) AS count FROM friend_posts p
          JOIN friendships f ON f.id=p.pair WHERE f.active=1 AND ? IN(f.first,f.second)
          AND (p.author=? OR p.hidden=0) ORDER BY p.author=? DESC,p.created DESC,p.id LIMIT 512`).all(
          uid,
          uid,
          uid,
          uid,
        )
        posts.sort((a, b) => b.created - a.created)
        const invitation = stmt('SELECT expires FROM friend_invites WHERE owner=? AND expires>?').get(
          uid,
          now,
        )
        return { people, posts, expires: invitation?.expires ?? 0 }
      }
      case 'invite': {
        schema()
        quota(uid)
        const code = randomBytes(18).toString('base64url')
        stmt('DELETE FROM friend_invites WHERE expires<=? OR owner=?').run(now, uid)
        stmt('INSERT INTO friend_invites VALUES(?,?,?)').run(uid, digest(code), now + duration)
        return { code, expires: now + duration }
      }
      case 'cancel': {
        schema()
        stmt('DELETE FROM friend_invites WHERE owner=?').run(uid)
        return { ok: true }
      }
      case 'join': {
        schema('code')
        check(typeof q.code === 'string' && /^[\w-]{24}$/.test(q.code))
        const offer = stmt(`SELECT owner FROM friend_invites JOIN users ON owner=uid AND enabled=1
          WHERE hash=? AND expires>? AND owner<>?`).get(digest(q.code), now, uid)
        if (!offer) missing()
        quota(uid)
        quota(offer.owner)
        const [a, b] = [uid, offer.owner].sort()
        if (stmt('SELECT 1 FROM friendships WHERE first=? AND second=?').get(a, b)) duplicate()
        const key = id()
        stmt('INSERT INTO friendships VALUES(?,?,?,?,0,?)').run(key, a, b, offer.owner, now)
        stmt('DELETE FROM friend_invites WHERE owner=?').run(offer.owner)
        return { id: key }
      }
      case 'approve':
      case 'remove': {
        schema('pair')
        const p = pair(q.pair)
        if (q.action === 'approve') {
          if (p.owner !== uid) missing()
          stmt('UPDATE friendships SET active=1 WHERE id=?').run(p.id)
        } else stmt('DELETE FROM friendships WHERE id=?').run(p.id)
        return { ok: true }
      }
      case 'publish': {
        schema('pair', 'id', 'kind', 'title', 'tracks', 'discussion')
        if (!pair(q.pair).active) missing()
        check(validId(q.id) && ['like', 'playlist'].includes(q.kind) && typeof q.discussion === 'boolean')
        check(
          Array.isArray(q.tracks) && q.tracks.length > 0 && q.tracks.length <= (q.kind === 'like' ? 1 : 1000),
        )
        const title = short(q.title, 160)
        const items = JSON.stringify(
          q.tracks.map((t) => {
            fields(t, ['id', 'seconds'])
            check(typeof t.id === 'string' && /^[1-9]\d{0,17}$/.test(t.id))
            check(Number.isSafeInteger(t.seconds) && t.seconds >= 0 && t.seconds <= 604800)
            return { id: t.id, seconds: t.seconds }
          }),
        )
        const old = stmt('SELECT * FROM friend_posts WHERE id=?').get(q.id)
        if (old) {
          if (
            old.author === uid &&
            old.pair === q.pair &&
            old.tracks === items &&
            old.kind === q.kind &&
            old.title === title &&
            !!old.discussion === q.discussion
          )
            return { id: q.id }
          duplicate()
        }
        limit(stmt('SELECT count(*) n FROM friend_posts WHERE author=?').get(uid).n < 100)
        limit(stmt('SELECT count(*) n FROM friend_posts WHERE pair=?').get(q.pair).n < 60)
        stmt('INSERT INTO friend_posts VALUES(?,?,?,?,?,?,?,0,?)').run(
          q.id,
          q.pair,
          uid,
          q.kind,
          title,
          items,
          Number(q.discussion),
          now,
        )
        return { id: q.id }
      }
      case 'read': {
        schema('post')
        const row = post(q.post)
        const comments = row.discussion
          ? stmt(`SELECT id,author=? AS own,position,at,message,created
          FROM friend_comments WHERE post=? ORDER BY created,rowid`).all(uid, row.id)
          : []
        return {
          id: row.id,
          pair: row.pair,
          title: row.title,
          kind: row.kind,
          own: row.author === uid,
          tracks: JSON.parse(row.tracks),
          discussion: !!row.discussion,
          comments,
        }
      }
      case 'comment': {
        schema('post', 'id', 'position', 'at', 'message')
        const row = post(q.post)
        if (!row.discussion) missing()
        check(validId(q.id) && Number.isSafeInteger(q.position) && q.position >= 0)
        const track = JSON.parse(row.tracks)[q.position]
        check(track)
        check(Number.isSafeInteger(q.at) && q.at >= 0 && q.at <= track.seconds)
        const message = short(q.message, 500)
        const old = stmt('SELECT * FROM friend_comments WHERE id=?').get(q.id)
        if (old) {
          if (
            old.post === row.id &&
            old.author === uid &&
            old.position === q.position &&
            old.at === q.at &&
            old.message === message
          )
            return { id: q.id }
          duplicate()
        }
        limit(stmt('SELECT count(*) n FROM friend_comments WHERE post=?').get(row.id).n < 100)
        stmt('INSERT INTO friend_comments VALUES(?,?,?,?,?,?,?)').run(
          q.id,
          row.id,
          uid,
          q.position,
          q.at,
          message,
          now,
        )
        return { id: q.id }
      }
      case 'erase': {
        schema('post', 'id')
        const row = post(q.post)
        check(validId(q.id))
        const deleted = stmt('DELETE FROM friend_comments WHERE id=? AND post=? AND (author=? OR ?)').run(
          q.id,
          row.id,
          uid,
          Number(row.author === uid),
        )
        if (!deleted.changes) missing()
        return { ok: true }
      }
      case 'discussion': {
        schema('post', 'enabled')
        const row = post(q.post)
        if (row.author !== uid) missing()
        check(typeof q.enabled === 'boolean')
        stmt('UPDATE friend_posts SET discussion=? WHERE id=?').run(Number(q.enabled), row.id)
        if (!q.enabled) stmt('DELETE FROM friend_comments WHERE post=?').run(row.id)
        return { ok: true }
      }
      case 'retract':
      case 'hide': {
        schema('post')
        const row = post(q.post)
        if (q.action === 'retract') {
          if (row.author !== uid) missing()
          stmt('DELETE FROM friend_posts WHERE id=?').run(row.id)
        } else {
          if (row.author === uid) missing()
          stmt('DELETE FROM friend_comments WHERE author=? AND post=?').run(uid, row.id)
          stmt('UPDATE friend_posts SET hidden=1 WHERE id=?').run(row.id)
        }
        return { ok: true }
      }
      default:
        check(false)
    }
  }
  return (uid, q) => store.transaction(() => action(uid, q))
}
