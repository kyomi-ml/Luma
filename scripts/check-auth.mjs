import { mkdtempSync, existsSync, readFileSync, rmSync, rmdirSync } from 'node:fs'
import { randomUUID } from 'node:crypto'
import assert from 'node:assert/strict'
import timers, { setTimeout as wait } from 'node:timers/promises'
import { syncBuiltinESMExports } from 'node:module'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { Socket } from 'node:net'
// Fail closed even if a future SDK bypasses the fetch fixture.
Socket.prototype.connect = () => assert.fail('Unexpected socket in authorization test')
const folder = mkdtempSync(join(tmpdir(), 'noctlume-auth-'))
const session = join(folder, 'session.bin')
process.on('exit', () => {
  rmSync(session, { force: true })
  rmSync(session + '.new', { force: true })
  rmdirSync(folder)
})
const fake = {
  isEncryptionAvailable: () => grant !== 'save-error',
  encryptString: (s) => Buffer.from(s),
  decryptString: (b) => b.toString(),
}
const uuid = '00000000-0000-4000-8000-000000000001'
let brokenLikes = false
let grant = 'approved',
  refresh = 0,
  polls = 0,
  codes = 0,
  pendingRequest
function untilCancelled(signal) {
  pendingRequest = signal
  return new Promise((resolve, reject) => signal.addEventListener('abort', () => reject(signal.reason)))
}
globalThis.fetch = async (input, opts) => {
  const u = new URL(input.url || input)
  const ok = (body) => Response.json(body)
  const reject = (error, status = 400) => Response.json({ error, error_description: 'private-fixture' }, { status })
  if (u.pathname === '/device/code') {
    assert.equal(new URLSearchParams(opts.body).get('device_name'), 'Luma')
    codes++
    if (grant === 'invalid-code') return ok({})
    if (grant === 'network') throw Error('private-fixture')
    if (grant === 'invalid-client') return reject('invalid_client', 401)
    return ok({
      user_code: 'TEST',
      device_code: 'test-only',
      verification_url: 'https://ya.ru/device',
      expires_in: grant === 'pending' ? 1 : 30,
      interval: 1,
    })
  }
  if (u.pathname.endsWith('/token')) {
    if (String(opts.body).includes('refresh_token')) refresh++
    else {
      polls++
      if (grant === 'denied') return reject('access_denied')
      if (grant === 'expired') return reject('expired_token')
      if (grant === 'invalid-token') return ok({})
      if (grant === 'pending' || (grant === 'retry' && polls === 1)) return reject('authorization_pending')
      if (grant === 'retry' && polls === 2) throw Error('private-fixture')
      if (grant === 'cancel-poll') return untilCancelled(opts.signal)
    }
    return ok({
      access_token: randomUUID(),
      refresh_token: randomUUID(),
      expires_in: -1,
      token_type: 'bearer',
    })
  }
  if (u.hostname === 'login.yandex.ru') return ok({ default_avatar_id: '12345/test' })
  if (u.pathname.endsWith('/likes/tracks/add-multiple') || u.pathname.endsWith('/likes/tracks/remove')) {
    assert.equal(opts.method, 'POST')
    return ok({ result: { revision: 2 } })
  }
  if (brokenLikes && u.pathname.endsWith('/likes/tracks')) return ok({ result: {} })
  if (u.pathname.endsWith('/likes/tracks'))
    return ok({
      result: { library: { uid: 12345, revision: 1, tracks: [{ id: uuid }, { id: 42 }, { id: 'invalid' }] } },
    })
  if (u.pathname.endsWith('/playlists/list')) return ok({ result: [{ uid: 12345, kind: 4, title: 'own' }] })
  if (u.pathname.endsWith('/likes/playlists'))
    return ok({
      result: [
        { playlist: { owner: { uid: 2 }, kind: 4, title: 'saved' } },
        { playlist: { uid: 12345, kind: 4, title: 'own' } },
      ],
    })
  if (u.pathname.endsWith('/tracks')) return ok({ result: [{ id: 42 }, { id: uuid }] })
  if (u.pathname.includes('account/status')) {
    if (grant === 'profile-error') return reject('forbidden', 403)
    if (grant === 'cancel-profile') return untilCancelled(opts.signal)
    return ok({ result: { account: { uid: 12345, displayName: 'QA' } } })
  }
  throw Error('Unsupported request in fixture')
}
// Force one early wake-up in the pending-code case. Keep the fixture's own
// waits and every other timer on the real clock.
const actualWait = timers.setTimeout
let wokeEarly = false
timers.setTimeout = (ms, value, options) => {
  if (!wokeEarly && grant === 'pending' && options?.signal && ms >= 500) {
    wokeEarly = true
    return actualWait(ms - 250, value, options)
  }
  return actualWait(ms, value, options)
}
syncBuiltinESMExports()
const { setupCatalog } = await import('../desktop/catalog.mjs')
const events = []
const capture = (name, value) => events.push({ name, value })
const ym = () => setupCatalog(folder, fake, capture)
async function waitFor(name) {
  for (let i = 0; i < 100; i++) {
    if (events.some((e) => e.name === name)) return
    if (events.some((e) => ['account', 'authError'].includes(e.name))) break
    await wait(50)
  }
  assert.fail('Missing event ' + name + ' during ' + grant)
}
let a = ym()
a.methods.login()
await waitFor('account')
assert.equal(a.methods.account()?.name, 'QA')
assert(!events.some((e) => /token|refresh/i.test(JSON.stringify(e))))
a = ym()
await a.restore()
assert.equal(a.methods.account()?.name, 'QA')
assert(refresh >= 1)
await a.methods.like(42, true)
await a.methods.like(uuid, false)
await assert.rejects(a.methods.like('invalid', true))
const lib = await a.methods.library()
assert.deepEqual(
  lib.tracks.map((t) => t.id),
  [uuid, '42'],
)
assert.deepEqual(
  lib.playlists.map((p) => p.title),
  ['own', 'saved'],
)
assert.match(await a.methods.avatar(), /get-yapic\/12345\/test/)
brokenLikes = true
await assert.rejects(a.methods.favorites())
assert.equal((await a.methods.playlists()).items.length, 2)
assert.equal((await a.methods.playlists()).partial, false)
a.methods.logout()
assert(!existsSync(session))
function begin(mode) {
  events.length = 0
  grant = mode
  polls = codes = 0
  pendingRequest = null
  a.methods.login()
}
for (const [mode, message, expectedPolls] of [
  ['invalid-code', /действительный код/, 0],
  ['invalid-client', /запрос приложения/, 0],
  ['network', /подключение/, 0],
  ['denied', /отклонён/, 1],
  ['expired', /истёк/, 1],
  ['pending', /истёк/, 1],
  ['invalid-token', /не подтвердил/, 1],
  ['profile-error', /профиль/, 1],
  ['save-error', /сохранить/, 1],
]) {
  begin(mode)
  await waitFor('authError')
  assert.equal(polls, expectedPolls, mode)
  assert.deepEqual(events.map((e) => e.name), expectedPolls ? ['code', 'authError'] : ['authError'], mode)
  assert.match(events.at(-1).value, message, mode)
  assert.doesNotMatch(JSON.stringify(events), /private-fixture|test-only|token|refresh/i)
  assert.equal(a.methods.account(), null)
  assert(!existsSync(session))
}
assert(wokeEarly)
begin('approved')
a.methods.stopLogin()
await wait(30)
assert.equal(a.methods.account(), null)
assert.deepEqual(events, [])
for (const mode of ['cancel-poll', 'cancel-profile']) {
  begin(mode)
  for (let i = 0; i < 50 && !pendingRequest; i++) await wait(10)
  assert(pendingRequest, mode)
  a.methods.stopLogin()
  assert(pendingRequest.aborted, mode)
  await wait(30)
  assert.deepEqual(events.map((e) => e.name), ['code'])
  assert(!existsSync(session))
}
begin('cancel-poll')
await waitFor('code')
const replaced = pendingRequest
begin('retry')
assert(replaced.aborted)
await waitFor('account')
assert.deepEqual(events.map((e) => e.name), ['code', 'account'])
assert.deepEqual(events[0].value, { code: 'TEST', expires: 30 })
assert.equal(polls, 3)
assert.equal(codes, 1)
const saved = readFileSync(session)
begin('denied')
await waitFor('authError')
assert(saved.equals(readFileSync(session)))
assert.equal(a.methods.account()?.name, 'QA')
a.methods.logout()
console.log('PASS mock authorization, restart, refresh, logout, errors, expiry, retry and cancellation')
