// Deterministic IPC peers. Never touches a running Discord or any user account.
import assert from 'node:assert/strict'
import { EventEmitter } from 'node:events'
import { mock } from 'node:test'
import { presence } from '../desktop/bridge.mjs'

const app = '123456789012345678'
const song = { title: 'Test', artist: 'Voice', start: 1900000000, end: 1900001000 }
const line = (n) => ({ ...song, line: 'Строка ' + n })
const flush = () => new Promise((resolve) => setImmediate(resolve))

function peer() {
  const calls = [], writes = [], alerts = []
  let online = 0, current, silent = false
  function connect(path) {
    const index = Number(path.match(/^\\\\[?]\\pipe\\discord-ipc-([0-9])$/)?.[1])
    calls.push(index)
    const pipe = new EventEmitter()
    pipe.destroy = () => queueMicrotask(() => pipe.emit('close'))
    pipe.reply = (value, op = 1) => {
      const body = Buffer.from(JSON.stringify(value))
      const header = Buffer.alloc(8)
      header.writeUInt32LE(op)
      header.writeUInt32LE(body.length, 4)
      pipe.emit('data', Buffer.concat([header, body]))
    }
    pipe.write = (bytes) => {
      const command = JSON.parse(bytes.subarray(8))
      if (command.args) {
        assert.equal(command.cmd, 'SET_ACTIVITY')
        assert.equal(command.args.pid, process.pid)
        writes.push(command.args.activity)
      } else assert.deepEqual(command, { client_id: app, v: 1 })
      if (!silent) queueMicrotask(() => pipe.reply(command.args
        ? { cmd: 'SET_ACTIVITY', nonce: command.nonce }
        : { evt: 'READY' }))
    }
    current = pipe
    queueMicrotask(() => pipe.emit(index === online ? 'connect' : 'error', Error('offline')))
    return pipe
  }
  const rpc = presence(connect, { now: () => Date.now(), notify: (info) => alerts.push(info) })
  return {
    ...rpc, calls, writes, alerts,
    get current() { return current },
    set online(value) { online = value },
    set silent(value) { silent = value },
  }
}

mock.timers.enable({ apis: ['Date', 'setTimeout'], now: song.start * 1000 })
async function advance(ms) {
  await flush()
  mock.timers.tick(ms)
  await flush()
}
try {
  const cdn = peer()
  await cdn.publish(app, { ...song, cover: 'https://music-avatars.music.yandex.net/get-music-content/100/a.1/100x100' })
  assert.equal(cdn.writes[0].assets?.large_image, 'https://avatars.yandex.net/get-music-content/100/a.1/400x400')
  cdn.close()
  const a = peer()
  await a.publish(app, { ...line(1), cover: 'https://avatars.mds.yandex.net/get-music-content/100/a.1/orig' })
  assert.deepEqual(a.writes[0], {
    type: 2, details: 'Test — Voice', state: 'Строка 1', status_display_type: 1,
    assets: { large_image: 'https://avatars.yandex.net/get-music-content/100/a.1/400x400', large_text: song.title },
    timestamps: { start: song.start, end: song.end },
  })
  await a.publish(app, { title: song.title, line: 'Тест!', start: 500, end: 100 })
  assert.deepEqual(a.writes[1], {
    type: 2, details: song.title, state: 'Тест!', status_display_type: 1, timestamps: { end: 100 },
  })
  await a.publish(app, { ...song, line: 'file:///private.txt' })
  assert.equal(a.writes.at(-1).state, song.artist)
  assert.equal(a.writes.at(-1).status_display_type, undefined)
  await a.publish(app, { ...song, cover: 'nm://app/files/art-' + 'a'.repeat(64) })
  assert.equal(a.writes.at(-1).assets, undefined, 'Local artwork must stay on the PC')
  await a.publish(app, { ...line(2), titleFromFile: true })
  assert.equal(a.writes.at(-1), null)
  await a.publish(app, { ...line(3), private: true })
  assert.equal(a.writes.at(-1), null)
  a.close()

  const b = peer()
  b.online = -1
  assert.equal(await b.publish(app, song), 'retrying')
  assert.deepEqual(b.calls, Array.from({ length: 10 }, (_, n) => n))
  assert.deepEqual(b.alerts, [{ id: app, status: 'retrying' }])
  assert.equal(await b.publish(app, line(11)), 'retrying')
  assert.equal(b.calls.length, 10, 'line changes bypassed reconnect delay')
  b.online = 3
  await advance(1000)
  assert.deepEqual(b.calls.slice(10), [0, 1, 2, 3])
  assert.equal(b.writes[0].state, 'Строка 11')
  assert.deepEqual(b.alerts.at(-1), { id: app, status: 'connected' })
  const stale = b.current
  stale.emit('close')
  b.online = 0
  await advance(1000)
  assert.equal(b.writes.length, 2)
  stale.reply({ evt: 'ERROR' })
  stale.emit('close')
  assert.equal(b.alerts.at(-1).status, 'connected')
  b.current.emit('error', Error('offline'))
  await b.publish(app, null)
  const count = b.calls.length
  await advance(60000)
  assert.equal(b.calls.length, count)
  b.close()

  const c = peer()
  await c.publish(app, line(1))
  const changes = []
  for (let i = 2; i < 40; ++i) changes.push(c.publish(app, line(i)))
  assert.equal(c.writes.length, 1)
  await advance(4100)
  await Promise.all(changes)
  assert.deepEqual(c.writes.map((w) => w.state), ['Строка 1', 'Строка 39'])
  const staleLine = c.publish(app, line(40))
  await c.publish(app, song)
  await staleLine
  assert.equal(c.writes.at(-1).state, song.artist)
  await advance(21000)
  assert.equal(c.writes.length, 3)
  await c.publish(app, line(41))
  const latest = c.publish(app, line(42))
  await c.publish(app, null)
  await latest
  assert.equal(c.writes.at(-1), null)
  await advance(21000)
  assert.equal(c.writes.at(-1), null)
  await c.publish(app, line(43))
  await c.publish(null)
  assert.equal(c.writes.at(-1), null)

  const d = peer()
  for (let i = 0; i < 5; i++) await d.publish(app, { ...song, title: 'Track ' + i })
  const waiting = d.publish(app, line(7))
  assert.equal(d.writes.filter(Boolean).length, 5)
  assert.equal(d.writes.at(-1), null, 'old track still visible during cooldown')
  await advance(20050)
  await waiting
  assert.equal(d.writes.at(-1).state, 'Строка 7')
  d.close()

  const e = peer()
  e.silent = true
  const stuck = e.publish(app, line(8))
  await advance(4000)
  assert.equal(await stuck, 'retrying')
  assert.equal(e.alerts.at(-1).status, 'retrying')
  await e.publish(null)
  await advance(60000)
  assert.equal(e.calls.length, 1)
  assert.deepEqual(e.writes, [])

  const f = peer()
  f.online = -1
  assert.equal(await f.publish(app, song), 'retrying')
  for (const wait of [1000, 2000, 4000, 8000, 16000, 30000, 30000]) {
    const probes = f.calls.length
    await advance(wait - 1)
    assert.equal(f.calls.length, probes)
    await advance(1)
    assert.equal(f.calls.length, probes + 10)
  }
  const before = f.calls.length
  assert.equal(await f.publish(app, { ...line(9), end: Math.floor(Date.now() / 1000) + 2 }), 'retrying')
  f.online = 0
  await advance(30000)
  assert.equal(f.calls.length, before, 'a completed recording was republished')
  f.close()

  const g = peer()
  g.silent = true
  const invalid = assert.rejects(g.publish(app, song))
  await flush()
  g.current.reply({ evt: 'ERROR' })
  await invalid
  assert.deepEqual(g.alerts, [{ id: app, status: 'error' }])
  await advance(60000)
  assert.equal(g.calls.length, 1)
  g.close()
} finally {
  mock.timers.reset()
}
console.log('PASS Discord lyrics, timestamps, pipe discovery, late startup, reconnect, coalescing and stop')
