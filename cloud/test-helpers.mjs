// Test-only adapter. No server switch or environment variable enables this OAuth stub.
import assert from 'node:assert/strict'
import { once } from 'node:events'
import { mkdtemp, rm, realpath } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join, dirname, basename } from 'node:path'
import { createCloud } from './server.mjs'
import { digest } from './store.mjs'

export function silence(length = 88244) {
  const audio = Buffer.alloc(length)
  audio.write('RIFF')
  audio.writeUInt32LE(length - 8, 4)
  audio.write('WAVEfmt ', 8)
  audio.writeUInt32LE(16, 16)
  audio.writeUInt16LE(1, 20)
  audio.writeUInt16LE(1, 22)
  audio.writeUInt32LE(44100, 24)
  audio.writeUInt32LE(88200, 28)
  audio.writeUInt16LE(2, 32)
  audio.writeUInt16LE(16, 34)
  audio.write('data', 36)
  audio.writeUInt32LE(length - 44, 40)
  return audio
}
export async function testCloud(options = {}) {
  const origin = options.origin ?? 'https://cloud.example.test'
  const parent = await realpath(tmpdir())
  const owns = !options.dir
  const dir = options.dir ?? (await mkdtemp(join(parent, 'noctlume-test-')))
  let current = 0
  const issued = new Map()
  const fetchImpl = async (url, request) => {
    assert.equal(request.redirect, 'error')
    if (url === 'https://oauth.yandex.ru/token') {
      assert.equal(request.method, 'POST')
      assert.equal(
        request.headers.Authorization,
        'Basic ' + Buffer.from('test-id:test-secret').toString('base64'),
      )
      const code = request.body.get('code')
      const ticket = issued.get(code)
      assert(ticket)
      assert.equal(
        Buffer.from(digest(request.body.get('code_verifier')), 'hex').toString('base64url'),
        ticket.challenge,
      )
      return Response.json({ access_token: 'fixture-' + code })
    }
    assert.equal(url, 'https://login.yandex.ru/info?format=json')
    const code = request.headers.Authorization.slice('OAuth fixture-'.length)
    const ticket = issued.get(code)
    assert(ticket)
    issued.delete(code)
    return Response.json({ id: ticket.id, display_name: 'Fixture ' + ticket.id, client_id: 'test-id' })
  }
  const cloud = createCloud({
    dir,
    origin,
    clientId: 'test-id',
    clientSecret: 'test-secret',
    fetchImpl,
    freeReserve: 0,
    ...options,
  })
  cloud.server.listen(0, '127.0.0.1')
  await once(cloud.server, 'listening')
  const base = 'http://127.0.0.1:' + cloud.server.address().port + '/api/v1'
  async function request(route, method = 'GET', data, token, headers = {}) {
    const body = Buffer.isBuffer(data) ? data : JSON.stringify(data)
    return fetch(base + route, {
      method,
      headers: {
        ...(token ? { Authorization: 'Bearer ' + token } : {}),
        ...(body && !Buffer.isBuffer(body) ? { 'Content-Type': 'application/json' } : {}),
        ...headers,
      },
      body,
      redirect: 'manual',
      signal: AbortSignal.timeout(10000),
    })
  }
  async function api(route, method = 'GET', data, token, expected = 200, headers = {}) {
    const response = await request(route, method, data, token, headers)
    const reply = await response.json()
    assert.equal(response.status, expected, route + ' ' + response.status + ' ' + (reply.error ?? ''))
    return reply
  }
  async function handshake(id = '123', name = 'ПК', login) {
    const started = login ?? (await api('/auth/start', 'POST', { name }))
    const link = new URL(started.url)
    assert.equal(link.origin, 'https://oauth.yandex.ru')
    assert.equal(link.searchParams.get('redirect_uri'), origin + '/api/v1/auth/callback')
    assert.equal(link.searchParams.get('code_challenge_method'), 'S256')
    const code = String(++current)
    const state = link.searchParams.get('state')
    issued.set(code, { id, challenge: link.searchParams.get('code_challenge') })
    const route = '/auth/callback?' + new URLSearchParams({ state, code })
    const result = await request(route)
    assert.equal(result.status, 303)
    const cookie = result.headers.get('set-cookie').split(';')[0]
    const approve = (pin = started.userCode, from = origin) =>
      fetch(base + '/auth/confirm', {
        method: 'POST',
        headers: { cookie, origin: from },
        body: new URLSearchParams({ code: pin }),
      })
    return { ticket: started.ticket, approve, route, cookie }
  }
  async function authorize(url, userCode, id = '123') {
    const { approve } = await handshake(String(id), undefined, { url, userCode })
    assert.equal((await approve()).status, 200)
  }
  async function verified(id = '123', name = 'ПК') {
    const { ticket, approve } = await handshake(id, name)
    assert.equal((await approve()).status, 200)
    return { ticket, ...(await api('/auth/poll', 'POST', { ticket })) }
  }
  async function login(id = '123', name = 'ПК') {
    const { ticket, state } = await verified(String(id), name)
    const auth =
      state === 'invite' ? { invite: cloud.store.invite({ bound: String(id) }).code } : { confirm: true }
    const result = await api('/auth/poll', 'POST', { ticket, ...auth })
    assert.equal(result.state, 'ready')
    return result
  }
  async function close() {
    await cloud.close()
    if (owns) {
      const actual = await realpath(dir)
      assert.equal(dirname(actual), parent)
      assert(basename(actual).startsWith('noctlume-test-'))
      await rm(actual, { recursive: true, force: true })
    }
  }
  return {
    ...cloud,
    base,
    dir,
    request,
    api,
    handshake,
    authorize,
    verified,
    login,
    closeServerOnly: cloud.close,
    close,
  }
}
