import { mkdirSync, existsSync } from 'node:fs'
import { randomUUID } from 'node:crypto'
import assert from 'node:assert/strict'
import { setTimeout as wait } from 'node:timers/promises'
import { resolve } from 'node:path'
const folder = resolve('.cache', 'auth-' + randomUUID())
mkdirSync(folder, { recursive: true })
const fake = {
  isEncryptionAvailable: () => true,
  encryptString: (s) => Buffer.from(s),
  decryptString: (b) => b.toString(),
}
const uuid = '00000000-0000-4000-8000-000000000001'
let brokenLikes = false
let grant = 'approved',
  refresh = 0
globalThis.fetch = async (input, opts) => {
  const u = new URL(input.url || input)
  const ok = (body) => Response.json(body)
  if (u.pathname.includes('device') || u.pathname.includes('user_code'))
    return ok({
      user_code: 'TEST',
      device_code: 'test-only',
      verification_url: 'https://ya.ru/device',
      expires_in: 30,
      interval: 1,
    })
  if (u.pathname.endsWith('/token')) {
    if (grant === 'denied') return Response.json({ error: 'access_denied' }, { status: 400 })
    if (String(opts.body).includes('refresh_token')) refresh++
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
  if (u.pathname.includes('account/status'))
    return ok({ result: { account: { uid: 12345, displayName: 'QA' } } })
  throw Error('Unsupported request in fixture')
}
const { setupCatalog } = await import('../desktop/catalog.mjs')
const events = []
const capture = (name, value) => events.push({ name, value })
const ym = () => setupCatalog(folder, fake, capture)
async function waitFor(name) {
  for (let i = 0; i < 100; i++) {
    if (events.some((e) => e.name === name)) return
    await wait(100)
  }
  assert.fail('Missing event ' + name)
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
assert(!existsSync(folder + '/session.bin'))
grant = 'denied'
events.length = 0
a.methods.login()
await waitFor('authError')
events.length = 0
grant = 'approved'
a.methods.login()
a.methods.stopLogin()
await wait(300)
assert.equal(a.methods.account(), null)
assert(!events.some((e) => e.name === 'code'))
console.log('PASS mock authorization, restart, refresh, logout, denial and cancellation')
