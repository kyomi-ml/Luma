import assert from 'node:assert/strict'
import { test } from 'node:test'
import { appendFile } from 'node:fs/promises'
import { execFileSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { join } from 'node:path'
import { digest, SESSION_DURATION } from './store.mjs'
import { MiB } from './input.mjs'
import { silence, testCloud } from './test-helpers.mjs'

const run = (title, fn, params = {}) =>
  test(title, async () => {
    let t = 1000000
    const app = await testCloud({ now: () => t, ...params })
    try {
      await fn(app, (dt) => (t += dt))
    } finally {
      await app.close()
    }
  })
function track(audio = silence()) {
  return {
    id: digest(audio),
    size: audio.length,
    type: 'audio/wav',
    title: 'Тишина',
    artist: 'Тест',
    seconds: 1,
  }
}
const patch = (app, file, block, token, offset = 0, status = 200) =>
  app.api('/uploads/' + file.id, 'PATCH', block, token, status, { 'Upload-Offset': String(offset) })
const fetchFile = async (app, item, token, start, end) => {
  const get = await app.request(
    '/files/' + item.id,
    'GET',
    undefined,
    token,
    start ? { Range: 'bytes=' + start + '-' + end } : {},
  )
  return Buffer.from(await get.arrayBuffer())
}

run(
  'Отсутствие конфигурации закрывает вход',
  async (app) => {
    await app.api('/auth/start', 'POST', {}, undefined, 503)
    assert((await fetch(new URL('/healthz', app.base))).ok)
  },
  { clientId: '', clientSecret: '' },
)

run(
  'Яндекс ID другого приложения не принимается, билет потрачен',
  async (app) => {
    const { ticket, url } = await app.api('/auth/start', 'POST', {})
    const state = new URL(url).searchParams.get('state')
    const result = await app.request('/auth/callback?code=example&state=' + state)
    assert.equal(result.status, 403)
    assert(!result.headers.has('set-cookie'))
    await app.api('/auth/poll', 'POST', { ticket }, undefined, 410)
  },
  {
    fetchImpl: async (url) =>
      url === 'https://oauth.yandex.ru/token'
        ? Response.json({ access_token: 'fixture' })
        : Response.json({ id: '123', client_id: 'other-app' }),
  },
)

run(
  'Локальное администрирование использует общую БД, не показывает хеши или коды при повторном запросе',
  async (app) => {
    const path = fileURLToPath(new URL('./admin.mjs', import.meta.url))
    const cli = (...args) =>
      JSON.parse(
        execFileSync(process.execPath, [path, ...args], {
          env: { ...process.env, NOCTLUME_DATA: app.dir },
          encoding: 'utf8',
        }),
      )
    const invite = cli('invite', '123', '1')
    const log = cli('invitations')
    assert.equal(log[0].id, invite.id)
    assert.equal(log[0].bound, '123')
    assert.equal(log[0].code, undefined)
    assert.equal(log[0].hash, undefined)
    assert(cli('cancel', invite.id).ok)
    const { ticket } = await app.verified()
    await app.api('/auth/poll', 'POST', { ticket, invite: invite.code }, undefined, 403)
    const active = cli('invite', '123')
    const result = await app.api('/auth/poll', 'POST', { ticket, invite: active.code })
    const [user] = cli('users')
    assert.equal(user.device, result.deviceId)
    assert.equal(user.hash, undefined)
    assert(cli('revoke', '123', user.device).ok)
    await app.api('/me', 'GET', undefined, result.token, 401)
    assert(cli('disable', '123').ok)
    assert(cli('enable', '123').ok)
    assert(cli('check').ok)
  },
  { now: Date.now },
)

run(
  'Резерв свободного пространства не расходуется на файлы, состояния и снимки',
  async (app) => {
    const { token } = await app.login()
    const previous = await app.api('/state', 'GET', undefined, token)
    await app.api('/uploads', 'POST', track(), token, 507)
    await app.api('/state', 'PUT', previous, token, 507)
    await app.api('/backups', 'POST', {}, token, 507)
    assert.deepEqual(await app.api('/state', 'GET', undefined, token), previous)
    assert.deepEqual(await app.api('/backups', 'GET', undefined, token), { backups: [] })
  },
  { freeReserve: Number.MAX_SAFE_INTEGER },
)

run(
  'Общая квота, лимит количества файлов, размер профиля и удаление незавершённых передач',
  async (app, tick) => {
    const a = await app.login()
    const b = await app.login('789')
    const { api } = app
    await api('/uploads', 'POST', track(silence(256)), a.token)
    await api('/uploads', 'POST', track(silence(64)), a.token, 507)
    await api('/uploads', 'POST', track(silence(512)), b.token, 507)
    tick(8 * 86400000)
    await app.collect()
    await api('/uploads', 'POST', track(silence(512)), b.token)
    const data = { queue: [{ id: 'one', title: 'x'.repeat(300) }], playlists: [] }
    await api('/state', 'PUT', { revision: 0, data }, a.token, 413)
    assert.equal((await api('/state', 'GET', undefined, a.token)).revision, 0)
  },
  { maxState: 256, maxFiles: 1, limit: 600 },
)

run('Яндекс ID, одноразовые коды, подтверждение устройства и привязка приглашения', async (app, tick) => {
  const { request, api, handshake, store } = app
  await api('/auth/start', 'POST', { id: '123' }, undefined, 400)
  const { approve, route, cookie, ticket } = await handshake('123', '<b>ПК</b>')
  const replay = await request(route)
  assert.equal(replay.status, 410)
  assert.equal(replay.headers.get('referrer-policy'), 'no-referrer')
  assert.equal((await request('/auth/confirm')).status, 410)
  const browser = await request('/auth/confirm', 'GET', undefined, undefined, { cookie })
  assert((await browser.text()).includes('&lt;b&gt;ПК'))
  assert.equal(browser.headers.get('referrer-policy'), 'same-origin')
  assert.equal((await approve(undefined, 'null')).status, 403)
  assert.equal((await approve(undefined, 'https://foreign.example')).status, 403)
  assert.equal((await approve('x')).status, 403)
  assert.deepEqual(await api('/auth/poll', 'POST', { ticket }), { state: 'pending' })
  assert.equal((await approve()).status, 200)
  assert.equal((await approve()).status, 410)
  const info = await api('/auth/poll', 'POST', { ticket })
  assert.equal(info.state, 'invite')
  assert.equal(info.account.id, '123')
  const first = store.invite({ bound: '124' })
  await api('/auth/poll', 'POST', { ticket, invite: first.code }, undefined, 403)
  const abandoned = store.invite()
  store.cancel(abandoned.id)
  await api('/auth/poll', 'POST', { ticket, invite: abandoned.code }, undefined, 403)
  const mine = store.invite({ bound: '123' })
  const result = await api('/auth/poll', 'POST', { ticket, invite: mine.code })
  assert.equal(result.state, 'ready')
  await api('/auth/poll', 'POST', { ticket, invite: mine.code }, undefined, 410)
  const second = await app.verified('124')
  const another = await api('/auth/poll', 'POST', { ticket: second.ticket, invite: first.code })
  assert.equal(another.account.id, '124')
  const expiring = store.invite({ hours: 1 })
  tick(3600000)
  const late = await app.verified('125')
  await api('/auth/poll', 'POST', { ticket: late.ticket, invite: expiring.code }, undefined, 403)
  tick(600000)
  await api('/auth/poll', 'POST', { ticket: late.ticket }, undefined, 410)
})

run('Одно приглашение, два одновременных запроса и один получатель', async (app) => {
  const one = await app.verified('11'),
    two = await app.verified('22')
  const invite = app.store.invite().code
  const responses = await Promise.all(
    [one, two].map((a) => app.request('/auth/poll', 'POST', { ticket: a.ticket, invite })),
  )
  assert.deepEqual(responses.map((r) => r.status).sort(), [200, 403])
})

run('Синхронизация, повторы, повтор запроса, ошибочная схема и конфликт двух устройств', async (app) => {
  const a = await app.login()
  const b = await app.login()
  const other = await app.login('789')
  const { api } = app
  const initial = await api('/state', 'GET', undefined, a.token)
  const song = { id: '42', title: 'Тест', artist: 'A', seconds: 120 }
  const queue = [song, { ...song, id: '43' }, song]
  const data = { queue, position: 2, time: 80, playlists: [{ id: 'p', title: 'Список', tracks: queue }] }
  const changed = await api('/state', 'PUT', { revision: 0, data }, a.token)
  assert.deepEqual(changed, { revision: 1, data })
  assert.deepEqual(await api('/state', 'GET', undefined, b.token), changed)
  assert.deepEqual(await api('/state', 'PUT', { revision: 0, data }, b.token), changed)
  await api('/state', 'PUT', { revision: 0, data: { ...data, time: 5 } }, b.token, 409)
  assert.deepEqual(await api('/state', 'GET', undefined, other.token), initial)
  await api('/state', 'PUT', { revision: 1, data: { ...data, privateSession: 'test' } }, b.token, 400)
  await api(
    '/state',
    'PUT',
    { revision: 1, data: { ...data, queue: [song, song, { ...song, path: '/absolute' }] } },
    b.token,
    400,
  )
  await api(
    '/state',
    'PUT',
    { revision: 1, data: { ...data, queue: [song, song, { ...song, fileId: digest('missing') }] } },
    b.token,
    409,
  )
  assert.deepEqual(await api('/state', 'GET', undefined, b.token), changed)
})

run('Сеансы, команды с TTL, разовое получение, истечение, отзыв и блокировка', async (app, tick) => {
  const a = await app.login(),
    b = await app.login(),
    other = await app.login('789')
  const { api, store } = app
  const send = (source, target, status = 200) =>
    api('/commands', 'POST', { deviceId: target.deviceId, action: 'next' }, source.token, status)
  const take = async () =>
    (await api('/commands', 'GET', undefined, b.token, 200, { 'X-Noctlume': '1' })).commands
  assert.equal((await api('/me', 'GET', undefined, a.token)).devices.length, 2)
  await send(other, b, 409)
  await send(a, b)
  await api('/commands', 'GET', undefined, b.token, 400)
  assert.equal((await take())[0].action, 'next')
  assert.deepEqual(await take(), [])
  await send(a, b)
  tick(31000)
  assert.deepEqual(await take(), [])
  tick(91000)
  await send(a, b, 409)
  await api('/me', 'GET', undefined, b.token)
  await send(a, b)
  await api('/devices/' + a.deviceId, 'DELETE', undefined, other.token, 404)
  await api('/devices/' + a.deviceId, 'DELETE', undefined, b.token)
  await api('/me', 'GET', undefined, a.token, 401)
  assert.deepEqual(await take(), [])
  store.access(a.account.id, false)
  await api('/me', 'GET', undefined, b.token, 401)
  const denied = await app.handshake()
  assert.equal((await denied.approve()).status, 200)
  await api('/auth/poll', 'POST', { ticket: denied.ticket }, undefined, 403)
  store.access(a.account.id, true)
  await api('/me', 'GET', undefined, b.token, 401)
  await api('/me', 'GET', undefined, other.token)
  tick(SESSION_DURATION)
  await api('/me', 'GET', undefined, other.token, 401)
})

run(
  'Прерванная запись, лишний хвост после сбоя, продолжение после перезапуска, Range и доступ',
  async (app) => {
    const a = await app.login(),
      other = await app.login('12')
    const audio = silence(4 * MiB + 1024)
    const file = track(audio)
    const route = '/files/' + file.id
    assert.deepEqual(await app.api('/uploads', 'POST', file, a.token), { offset: 0, complete: false })
    const first = await patch(app, file, audio.subarray(0, 512), a.token)
    assert.deepEqual(first, { offset: 512, complete: false })
    await patch(app, file, audio.subarray(0, 512), a.token, 0, 409)
    await app.api(route, 'GET', undefined, a.token, 404)
    await app.api(route, 'GET', undefined, other.token, 404)
    await app.api(route, 'GET', undefined, undefined, 401)
    await appendFile(join(app.dir, 'audio', '123', file.id), Buffer.alloc(64))
    await app.closeServerOnly()
    const next = await testCloud({ dir: app.dir, now: () => 1000001 })
    try {
      assert.deepEqual(await next.api('/uploads', 'POST', file, a.token), first)
      await patch(next, file, audio.subarray(512), a.token, 512, 413)
      const middle = await patch(next, file, audio.subarray(512, 1024), a.token, 512)
      assert.equal(middle.offset, 1024)
      const last = await patch(next, file, audio.subarray(1024), a.token, 1024)
      assert.deepEqual(last, { offset: audio.length, complete: true })
      assert.deepEqual(await next.api('/uploads', 'POST', file, a.token), last)
      assert.deepEqual((await next.api('/files', 'GET', undefined, a.token)).files, [file])
      assert.deepEqual(await fetchFile(next, file, a.token), audio)
      assert.deepEqual(await fetchFile(next, file, a.token, 8, 11), Buffer.from('WAVE'))
      const head = await next.request(route, 'HEAD', undefined, a.token, { Range: 'bytes=-5' })
      assert.equal(head.status, 206)
      assert.equal(head.headers.get('content-length'), '5')
      assert.equal(
        head.headers.get('content-range'),
        'bytes ' + (audio.length - 5) + '-' + (audio.length - 1) + '/' + audio.length,
      )
      await next.api(route, 'GET', undefined, a.token, 416, { Range: 'bytes=9-3' })
      await next.api(route, 'GET', undefined, other.token, 404)
      await next.api(route, 'DELETE', undefined, other.token, 404)
      assert.deepEqual((await next.api('/files', 'GET', undefined, other.token)).files, [])
      const b = await next.login()
      await next.api('/devices/' + a.deviceId, 'DELETE', undefined, b.token)
      await next.api(route, 'GET', undefined, a.token, 401)
    } finally {
      await next.close()
    }
  },
)

run(
  'Контроль целостности, неподходящий формат, превышение квоты, повтор и одновременная запись',
  async (app) => {
    const { token } = await app.login()
    const audio = silence()
    const file = track(audio)
    await app.api('/uploads', 'POST', track(silence(200000)), token, 507)
    await app.api('/uploads', 'POST', file, token)
    const bad = Buffer.from(audio)
    bad[100] = 1
    await patch(app, file, bad, token, 0, 422)
    const other = track(Buffer.alloc(1000))
    await app.api('/uploads', 'POST', other, token)
    await patch(app, other, Buffer.alloc(1000), token, 0, 415)
    await app.api('/uploads', 'POST', file, token)
    const responses = await Promise.all(
      [1, 2].map(() => app.request('/uploads/' + file.id, 'PATCH', audio, token, { 'Upload-Offset': '0' })),
    )
    assert.deepEqual(responses.map((r) => r.status).sort(), [200, 409])
    assert.deepEqual(await fetchFile(app, file, token), audio)
  },
  { quota: 100000 },
)

run('Копия удерживает аудиофайл, восстанавливает список и создаёт страховочную версию', async (app) => {
  const { token } = await app.login()
  const other = await app.login('9876')
  const { api } = app
  const audio = silence()
  const file = track(audio)
  await api('/uploads', 'POST', file, token)
  await patch(app, file, audio, token)
  const old = await api('/state', 'GET', undefined, token)
  const data = {
    ...old.data,
    playlists: [
      {
        id: 'a',
        title: 'Плейлист',
        tracks: [{ id: file.id, fileId: file.id, title: 'Тишина', artist: 'Тест', seconds: 1 }],
      },
    ],
  }
  await api('/state', 'PUT', { revision: 0, data }, token)
  const saved = await api('/backups', 'POST', {}, token)
  assert.equal(saved.revision, 1)
  await api('/files/' + file.id, 'DELETE', undefined, token, 409)
  await api('/state', 'PUT', { revision: 1, data: old.data }, token)
  await api('/files/' + file.id, 'DELETE', undefined, token)
  await api('/files/' + file.id, 'GET', undefined, token, 404)
  assert.deepEqual((await api('/backups', 'GET', undefined, other.token)).backups, [])
  const route = '/backups/' + saved.id + '/restore'
  await api(route, 'POST', { revision: 0 }, other.token, 404)
  await api(route, 'POST', { revision: 1 }, token, 409)
  const restored = await api(route, 'POST', { revision: 2 }, token)
  assert.equal(restored.revision, 3)
  assert.deepEqual(restored.data, data)
  assert(restored.before.automatic)
  assert.deepEqual(await fetchFile(app, file, token), audio)
  await api('/backups/' + saved.id, 'DELETE', undefined, token)
  assert.equal((await api('/backups', 'GET', undefined, token)).backups.length, 1)
  assert.deepEqual(await fetchFile(app, file, token), audio)
})
