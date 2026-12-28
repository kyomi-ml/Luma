import assert from 'node:assert/strict'
import { once } from 'node:events'
import { randomUUID } from 'node:crypto'
import { createServer, connect, Socket } from 'node:net'
import { readFile } from 'node:fs/promises'
import { runInNewContext } from 'node:vm'
import { setTimeout as wait } from 'node:timers/promises'
import { addresses, publicIPv4, widgetDirectory, widgetHosts } from '../cloud/widget-network.mjs'
import { widgetDirectoryRequest, widgetNetwork, createWidgetRoutes } from '../desktop/widget-network.mjs'
import { widgetService } from '../desktop/soundcloud.mjs'
import { testCloud } from '../cloud/test-helpers.mjs'

const loopback = !process.argv.includes('--no-sockets')
const host = 'w.soundcloud.com'
const endpoint = 'https://w.soundcloud.com/player/'
const pac = (await readFile(new URL('../src-tauri/src/widget.pac', import.meta.url), 'utf8')).replace(
  '{{PORT}}',
  '55633',
)
const choose = runInNewContext(pac + '; FindProxyForURL')
assert.ok(widgetHosts.includes('widget.sndcdn.com'), 'The player scripts also need the backup route')
assert.ok(widgetHosts.includes('api-widget.soundcloud.com'), 'The official frame fetches metadata from its own API')
assert.ok(widgetHosts.includes('wave.sndcdn.com'))
for (const name of widgetHosts)
  assert.equal(choose('https://' + name + '/', name), 'PROXY 127.0.0.1:55633; DIRECT', name)
for (const name of [
  'localhost',
  'api.soundcloud.com.localhost',
  'w.soundcloud.com.example.org',
  'avatars.yandex.net',
  'tauri.localhost',
  '127.0.0.1',
  'music.yukihoshi.online',
  'soundcloud.com.attacker',
  'sndcdn.com',
  'google.com',
])
  assert.equal(choose('https://' + name + '/', name), 'DIRECT')
assert.equal(choose('http://' + host + '/', host), 'DIRECT')
for (const ip of [
  '0.0.0.0',
  '::1',
  '127.0.0.1',
  '127.1',
  '127.99.99.1',
  '169.254.169.254',
  '::ffff:127.0.0.1',
  '10.2.3.4',
  '172.16.0.1',
  '172.31.0.1',
  '192.168.11.3',
  '192.0.0.1',
  '192.0.2.1',
  '203.0.113.1',
  '198.51.100.1',
  '100.64.1.1',
  '100.127.0.1',
  '198.18.11.2',
  '224.1.1.1',
  '255.255.255.255',
  '1.2.3.4:443',
  'other',
  null,
  42,
])
  assert.equal(publicIPv4(ip), false, String(ip))
assert.deepEqual(addresses(['1.1.1.1', '1.1.1.1', { address: '8.8.8.8' }, '0.0.0.0']), ['1.1.1.1', '8.8.8.8'])
let lookups = 0,
  t = 0
const lookup = async (name, options) => {
  assert(widgetHosts.includes(name))
  assert.equal(options.family, 4)
  lookups++
  return [{ address: '127.0.0.1' }, { address: '8.8.8.8' }]
}
const dir = widgetDirectory(lookup, () => t)
const [a, b] = await Promise.all([dir(), dir()])
assert.deepEqual(a, b)
assert.deepEqual(a[host], ['8.8.8.8'])
assert.equal(lookups, widgetHosts.length)
t += 61000
await dir()
assert.equal(lookups, widgetHosts.length * 2)
if (loopback) {
  const cloud = await testCloud({ widgetLookup: lookup })
  try {
    assert.deepEqual((await cloud.api('/soundcloud/routes'))[host], ['8.8.8.8'])
    const code = (await cloud.request('/soundcloud/routes?host=private.invalid')).status
    assert.ok([400, 401, 404].includes(code), String(code))
  } finally {
    await cloud.close()
  }
}
const ctrl = new AbortController()
const filtered = await widgetDirectoryRequest(ctrl.signal, async (url, init) => {
  assert.equal(url, 'https://music.yukihoshi.online/api/v1/soundcloud/routes')
  assert.equal(init.credentials, 'omit')
  assert.equal(init.redirect, 'error')
  return Response.json({ [host]: ['1.1.1.1', '192.168.24.5'], unknown: ['1.2.3.4'] })
})
assert.deepEqual(filtered[host], ['1.1.1.1'])
assert.equal(filtered.unknown, undefined)
await assert.rejects(
  widgetDirectoryRequest(ctrl.signal, async () => Response.json({ str: 'x'.repeat(15000) })),
)
let clock = 0,
  healthy = true,
  fresh = 0
const retention = widgetDirectory(
  async (name) => {
    fresh++
    if (!healthy && name === host) throw Error()
    return ['1.1.1.1']
  },
  () => clock,
)
assert.deepEqual((await retention())[host], ['1.1.1.1'])
healthy = false
clock = 61000
assert.deepEqual((await retention())[host], ['1.1.1.1'])
const before = fresh
await retention()
assert.equal(fresh, before)
clock = 182000
assert.equal((await retention())[host], undefined)
let assisted = 0
const routes = createWidgetRoutes({
  resolve: lookup,
  directory: async () => {
    assisted++
    return filtered
  },
  now: () => t,
  probe: async (name, ip) => {
    assert.equal(name, host)
    if (ip === '8.8.8.8') throw Error('unresponsive')
    assert.equal(ip, '1.1.1.1')
    return ip
  },
})
await assert.rejects(routes.address(host, ctrl.signal, false))
assert.throws(() => routes.address('untrusted.example', ctrl.signal, true))
assert.equal(assisted, 0)
const [first, second] = await Promise.all([
  routes.address(host, ctrl.signal, true),
  routes.address(host, ctrl.signal, true),
])
assert.deepEqual(first, { address: '1.1.1.1', assisted: true })
assert.deepEqual(second, first)
assert.equal(assisted, 1)
const invalidCert = Object.assign(new Error('cert'), { code: 'ERR_TLS_CERT_ALTNAME_INVALID' })
const distrust = createWidgetRoutes({
  resolve: lookup,
  probe: async () => {
    throw invalidCert
  },
  directory: async () => {
    assisted++
    return filtered
  },
})
await assert.rejects(distrust.address(host, ctrl.signal, true), /cert/)
assert.equal(assisted, 1)
// A DNS list can contain a healthy edge and a second edge which stops
// answering after our TLS probe. A retry must not stick to the stale winner.
const rotating = createWidgetRoutes({
  resolve: async () => ['1.1.1.1', '8.8.8.8'],
  probe: async (_, ip) => ip,
  now: () => t,
})
assert.equal((await rotating.address(host, ctrl.signal, true)).address, '1.1.1.1')
rotating.forget(host, '1.1.1.1')
assert.equal((await rotating.address(host, ctrl.signal, true)).address, '8.8.8.8')
// If the two lists overlap, an intermittent reset should get one bounded retry.
let attempts = 0
const transient = createWidgetRoutes({
  resolve: lookup,
  directory: async () => ({ [host]: ['8.8.8.8'] }),
  probe: async (_, ip) => {
    if (!attempts++) throw Error('reset')
    return ip
  },
})
assert.deepEqual(await transient.address(host, ctrl.signal, true), { address: '8.8.8.8', assisted: true })
assert.equal(attempts, 2)
// The local OS can return a virtual benchmark address for a real public
// service. Accept it only from local resolution and require verified TLS.
// Never accept that address from the public directory or open LAN sockets.
let tried = []
const mapped = createWidgetRoutes({
  resolve: async () => [{ address: '198.18.11.3' }, { address: '10.0.0.3' }],
  probe: async (name, ip) => {
    tried.push([name, ip])
    return ip
  },
})
assert.deepEqual(await mapped.address(host, ctrl.signal, false), { address: '198.18.11.3', assisted: false })
assert.deepEqual(tried, [[host, '198.18.11.3']])
const mappedRemote = createWidgetRoutes({
  resolve: async () => [],
  directory: async () => ({ [host]: ['198.18.11.3'] }),
  probe: async (name, ip) => {
    tried.push([name, ip])
    return ip
  },
})
await assert.rejects(mappedRemote.address(host, ctrl.signal, true))
assert.equal(tried.length, 1)
const stopped = new AbortController()
const hanging = createWidgetRoutes({ resolve: () => new Promise(() => {}) })
const aborting = hanging.address(host, stopped.signal, true)
stopped.abort()
await assert.rejects(aborting, { name: 'AbortError' })
console.log(
  'PASS fixed domain directory, cache, non-public IP rejection, cancellation and certificate policy',
)

// Never share a diagnostic result across settings or apply a late cancellation
// to a newer check. Port zero and injected route probes keep this test offline.
const probes = []
const diagnostics = widgetNetwork(0, {
  routes: {
    address(name, signal, assistance) {
      return new Promise((resolve, reject) => {
        probes.push({ name, signal, assistance, finish: () => resolve({ assisted: assistance }) })
        signal.addEventListener('abort', () => reject(signal.reason), { once: true })
      })
    },
  },
})
const panel = widgetService(0, diagnostics)
const actions = panel.actions
try {
  const one = randomUUID()
  const two = randomUUID()
  const first = actions.soundcloudCheck(true, one)
  assert.equal(first, actions.soundcloudCheck(true, one))
  const second = actions.soundcloudCheck(false, two)
  assert.notEqual(first, second, 'Switching off assistance must not reuse assisted checks')
  assert.equal(probes.length, 8)
  assert.deepEqual(probes.slice(0, 4).map(({ name }) => name), [
    'soundcloud.com',
    'w.soundcloud.com',
    'api-widget.soundcloud.com',
    'widget.sndcdn.com',
  ])
  assert(probes.slice(0, 4).every((p) => p.assistance && p.signal.aborted))
  assert.equal(await first, false)
  assert.equal(actions.soundcloudCancelCheck(one), false)
  for (const probe of probes.slice(4)) {
    assert(!probe.assistance && !probe.signal.aborted)
    probe.finish()
  }
  assert.deepEqual(await second, {
    metadata: 'direct',
    player: 'direct',
    api: 'direct',
    assets: 'direct',
    available: false,
  })
  const third = actions.soundcloudCheck(true, one)
  assert.equal(actions.soundcloudCancelCheck(two), false)
  assert.equal(actions.soundcloudCancelCheck(one), true)
  assert.equal(await third, false)
  const fourth = actions.soundcloudCheck(false, two)
  panel.end()
  assert.equal(await fourth, false)
  const fifth = actions.soundcloudCheck(true, randomUUID())
  diagnostics.close()
  assert.equal(await fifth, false)
} finally {
  panel.close()
}

const demoLink = 'https://soundcloud.com/demo/sample'
const demoResponse = () => Response.json({
  html: '<iframe src="https://w.soundcloud.com/player/?url=https%3A%2F%2Fapi.soundcloud.com%2Ftracks%2F312"></iframe>',
})
const opens = widgetService(0, widgetNetwork(0, { direct: async () => demoResponse() }))
try {
  const firstTicket = randomUUID()
  const secondTicket = randomUUID()
  await opens.actions.soundcloud(demoLink, firstTicket, false)
  await opens.actions.soundcloud(demoLink, secondTicket, false)
  opens.actions.soundcloudCancel(firstTicket)
  opens.actions.soundcloudClose(firstTicket)
  assert.equal(opens.actions.soundcloudStatus(firstTicket), false)
  assert.deepEqual(opens.actions.soundcloudStatus(secondTicket), { assisted: false, available: false })
  opens.end()
  assert.equal(opens.actions.soundcloudStatus(secondTicket), false)
} finally {
  opens.close()
}

// A resolver may complete after its caller is gone. It cannot supply an old
// answer to a newly opened widget, or replace its fresh cache entry.
let release
let lookupsStarted = 0
const disconnected = new AbortController()
const replacement = new AbortController()
const changes = createWidgetRoutes({
  resolve: async () => [],
  directory: async () => {
    if (++lookupsStarted === 1) return new Promise((finish) => { release = finish })
    return { [host]: ['1.1.1.1'] }
  },
  probe: async (_, ip) => ip,
})
const obsolete = changes.address(host, disconnected.signal, true)
await wait(0)
assert.equal(typeof release, 'function')
disconnected.abort()
const current = changes.address(host, replacement.signal, true)
await wait(0)
release({ [host]: ['8.8.8.8'] })
await assert.rejects(obsolete, { name: 'AbortError' })
assert.equal((await current).address, '1.1.1.1')
changes.forget(host)
assert.equal((await changes.address(host, replacement.signal, true)).address, '1.1.1.1')
assert.equal(lookupsStarted, 2)
console.log('PASS isolated diagnostics, cancellation, logout and delayed directory recovery')

if (loopback) {
  // Only loopback traffic. Keep WebView TLS bytes completely opaque to the bridge.
  const echo = createServer((s) => s.pipe(s))
  echo.listen(0, '127.0.0.1')
  await once(echo, 'listening')
  const temporary = createServer()
  temporary.listen(0, '127.0.0.1')
  await once(temporary, 'listening')
  const port = temporary.address().port
  await new Promise((r) => temporary.close(r))
  let opening = 0
  const net = widgetNetwork(port, {
    routes,
    connect: (opts) => {
      assert.deepEqual(opts, { host: '1.1.1.1', port: 443, family: 4 })
      if (++opening === 1) {
        const broken = new Socket()
        queueMicrotask(() => broken.destroy(Error('interrupted TCP connect')))
        return broken
      }
      return connect(echo.address().port, '127.0.0.1')
    },
    direct: async () => demoResponse(),
  })
  const widget = widgetService(port, net)
  const ticket = randomUUID()
  const wire = async (target, ok = false) => {
    const socket = connect(port, '127.0.0.1')
    socket.setTimeout(3000, () => socket.destroy())
    await once(socket, 'connect')
    socket.write('CONNECT ' + target + ' HTTP/1.1\r\nHost: ' + target + '\r\n\r\n')
    const [reply] = await once(socket, 'data')
    assert.match(String(reply), ok ? /^HTTP\/1.1 200/ : /^HTTP\/1.1 403/)
    if (!ok) socket.destroy()
    return socket
  }
  try {
    await wait(30)
    await wire(host + ':443')
    const answer = await widget.actions.soundcloud(demoLink, ticket, true)
    assert.equal(answer.id, '312')
    for (const name of [
      'localhost:443',
      '127.0.0.1:443',
      host + ':80',
      host + '.invalid:443',
      'bad@' + host + ':443',
    ])
      await wire(name)
    assert.equal(widget.actions.soundcloudStatus(ticket).available, true)
    const socket = await wire(host + ':443', true)
    assert.equal(opening, 2)
    const bytes = Buffer.from([1, 0, 254, 45, 128, 0, 13])
    socket.write(bytes)
    const [copy] = await once(socket, 'data')
    assert.deepEqual(copy, bytes)
    assert.equal(widget.actions.soundcloudStatus(ticket).assisted, true)
    widget.actions.soundcloudClose('old')
    assert.equal(widget.actions.soundcloudStatus(ticket).available, true)
    const ending = once(socket, 'close')
    widget.actions.soundcloudClose(ticket)
    await ending
    assert.equal(widget.actions.soundcloudStatus(ticket), false)
    await wire(host + ':443')
    await assert.rejects(net.request(endpoint, { signal: ctrl.signal }))
  } finally {
    widget.close()
    echo.close()
  }
  console.log(
    'PASS loopback-only widget path, per-ticket lifetime, fixed targets, byte-for-byte transfer and close',
  )
}
