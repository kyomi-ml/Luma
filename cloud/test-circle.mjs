import { test } from 'node:test'
import assert from 'node:assert/strict'
import { testCloud } from './test-helpers.mjs'

const pub = 'f'.repeat(32)
const note = 'a'.repeat(32)
const shared = {
  action: 'publish',
  id: pub,
  kind: 'playlist',
  tracks: [
    { id: '315', seconds: 120 },
    { id: '315', seconds: 120 },
  ],
  title: 'Test',
  discussion: true,
}
async function fixture(t) {
  let now = Date.now()
  const app = await testCloud({ now: () => now })
  t.after(() => app.close())
  const [a, b, c] = await Promise.all(['101', '202', '303'].map((uid) => app.login(uid)))
  const send = (person, entry, status = 200) => app.api('/circle', 'POST', entry, person?.token, status)
  return {
    app,
    a,
    b,
    c,
    send,
    advance: (ms) => {
      now += ms
    },
  }
}
test('Only distinct invited accounts can confirm a single-use friend code. Revocation and expiry are enforced.', async (t) => {
  const { app, a, b, c, send, advance } = await fixture(t)
  const list = { action: 'list' }
  await send(null, list, 401)
  await send(a, null, 400)
  await send(a, { ...list, uid: '202' }, 400)
  const join = (code) => ({ action: 'join', code })
  let { code } = await send(a, { action: 'invite' })
  await send(a, join(code), 404)
  await send(a, { action: 'cancel' })
  await send(b, join(code), 404)
  code = (await send(a, { action: 'invite' })).code
  advance(15 * 60000)
  await send(b, join(code), 404)
  code = (await send(a, { action: 'invite' })).code
  const { id: pair } = await send(b, join(code))
  await send(c, join(code), 404)
  assert.equal((await send(a, list)).people[0].incoming, 1)
  await send(b, { action: 'approve', pair }, 404)
  await send(b, { ...shared, pair }, 404)
  await send(a, { action: 'approve', pair })
  await send(c, { action: 'remove', pair }, 404)
  const result = await send(b, list)
  assert.deepEqual(
    result.people.map((p) => [p.id, p.active]),
    [[pair, 1]],
  )
  assert(!JSON.stringify(result).includes(a.token))
  assert(!Object.hasOwn(result.people[0], 'uid'))
  await send(b, { action: 'remove', pair })
  await send(a, { ...shared, pair }, 404)
  assert.deepEqual((await send(a, list)).people, [])
  const invitation = await send(b, { action: 'invite' })
  const friend = await send(a, join(invitation.code))
  await send(b, { action: 'approve', pair: friend.id })
  app.store.access('202', false)
  assert.deepEqual((await send(a, list)).people, [])
  await send(b, list, 401)
  app.store.access('202', true)
  assert.deepEqual((await send(a, list)).people, [])
})
test('Personal links never contain files. Only participants see likes, copies and comments. Mutations check authorship.', async (t) => {
  const { a, b, c, send } = await fixture(t)
  const offer = await send(a, { action: 'invite' })
  const { id: pair } = await send(b, { action: 'join', code: offer.code })
  await send(a, { action: 'approve', pair })
  for (const sample of [
    { tracks: [{ id: '1', file: 'secret', seconds: 45 }] },
    { title: 'file:///tmp/private' },
    { title: 'https://example.test' },
    { kind: 'like' },
    { tracks: [] },
    { tracks: [{ id: 'local-4', seconds: 12 }] },
    { tracks: [{ id: '0', seconds: 120 }] },
    { tracks: [{ id: '5', seconds: 640000 }] },
    { tracks: [{ id: '5', seconds: 23, audio: 'a' }] },
  ])
    await send(a, { ...shared, pair, ...sample }, 400)
  const result = await send(a, { ...shared, pair })
  assert.deepEqual(await send(a, { ...shared, pair }), result)
  await send(a, { ...shared, pair, title: 'Different' }, 409)
  const read = { action: 'read', post: pub }
  const comment = { action: 'comment', id: note, post: pub, position: 1, at: 85, message: 'This part' }
  const erase = { action: 'erase', id: note, post: pub }
  const retract = { action: 'retract', post: pub }
  const disable = { action: 'discussion', post: pub, enabled: false }
  for (const item of [read, comment, erase, retract, disable]) await send(c, item, 404)
  for (const item of [retract, disable]) await send(b, item, 404)
  assert.equal((await send(c, { action: 'list' })).posts.length, 0)
  assert.deepEqual((await send(b, read)).tracks, shared.tracks)
  for (const fields of [
    { at: 121 },
    { position: -1 },
    { position: { toString: 0 } },
    { at: 1.5 },
    { message: ' ' },
    { message: 'x'.repeat(501) },
  ])
    await send(b, { ...comment, ...fields }, 400)
  await send(b, comment)
  await send(b, comment)
  const reply = await send(a, read)
  assert.equal(reply.comments.length, 1)
  assert.equal(reply.comments[0].at, 85)
  assert.equal(reply.comments[0].own, 0)
  await send(b, erase)
  await send(a, comment)
  await send(b, erase, 404)
  await send(a, disable)
  await send(b, comment, 404)
  assert.equal((await send(a, read)).comments.length, 0)
  await send(a, { ...disable, enabled: true })
  const like = { ...shared, kind: 'like', pair, id: 'b'.repeat(32), tracks: shared.tracks.slice(0, 1) }
  await send(a, like)
  assert.equal((await send(b, { action: 'list' })).posts.length, 2)
  await send(b, { action: 'hide', post: like.id })
  await send(b, { action: 'read', post: like.id }, 404)
  assert.equal((await send(b, { action: 'list' })).posts.length, 1)
  await send(a, retract)
  await send(b, read, 404)
  await send(a, { action: 'remove', pair })
  await send(a, { action: 'read', post: like.id }, 404)
})
