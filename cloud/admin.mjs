// Local administration only. Use the same non-privileged OS account and data directory as the service.
import { Store } from './store.mjs'
import { config } from './server.mjs'
import { check, Problem } from './input.mjs'
import { checkDatabase, readDatabase, status } from './diagnostics.mjs'

const help =
  'node cloud/admin.mjs invite [YANDEX_ID|-] [HOURS] | cancel INVITE_ID | invitations | users | disable YANDEX_ID | enable YANDEX_ID | revoke YANDEX_ID DEVICE_ID | check | status | verify-backup DIRECTORY'
function admin(db, args) {
  const [action, value, extra] = args
  switch (action) {
    case 'invite':
      return db.invite({ bound: !value || value === '-' ? null : value, hours: Number(extra ?? 24) })
    case 'cancel':
      db.cancel(value)
      return { ok: true }
    case 'invitations':
      return db
        .stmt('SELECT id,bound,expires,used,cancelled FROM invites ORDER BY rowid DESC LIMIT 100')
        .all()
    case 'users':
      return db
        .stmt(
          'SELECT u.uid,u.enabled,s.device,s.seen FROM users u LEFT JOIN sessions s ON s.uid=u.uid AND s.expires>? ORDER BY u.uid,s.seen DESC',
        )
        .all(db.now())
    case 'disable':
    case 'enable':
      db.access(value, action === 'enable')
      return { ok: true }
    case 'revoke':
      return db.revoke(value, extra)
    default:
      throw new Problem(400, 'usage', help)
  }
}
process.umask(0o077)
const args = process.argv.slice(2)
if (!args.length || args[0] === '--help') {
  console.log(help)
} else {
  let db
  try {
    check(args.length <= 3 && !args.some((a) => a.startsWith('--')), 400, 'usage', help)
    const settings = config()
    let result
    if (args[0] === 'status' || args[0] === 'check') {
      check(args.length === 1, 400, 'usage', help)
      result = args[0] === 'status' ? status(settings) : readDatabase(settings.dir, checkDatabase)
      if (!result.ok) process.exitCode = 2
    } else if (args[0] === 'verify-backup') {
      check(args.length === 2 && args[1].trim(), 400, 'usage', help)
      const { verifyBackup } = await import('./verify-backup.mjs')
      result = await verifyBackup(settings, args[1])
    } else {
      db = new Store(settings)
      result = admin(db, args)
    }
    console.log(JSON.stringify(result, null, 2))
  } catch (e) {
    console.error(
      e instanceof Problem ? e.message : 'Операция отменена. Проверьте аргументы и каталог данных.',
    )
    process.exitCode = 1
  } finally {
    db?.close()
  }
}
