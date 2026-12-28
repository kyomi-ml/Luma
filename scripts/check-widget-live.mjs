// Manual smoke only. Public oEmbed metadata and HEAD for the widget library.
// No user session, account, media, changes to OS networking or audio output.
import { strict as assert } from 'node:assert'
import { randomUUID } from 'node:crypto'
import { once } from 'node:events'
import { createServer } from 'node:net'
import { request } from 'node:http'
import { connect as tls } from 'node:tls'
import { setTimeout as wait } from 'node:timers/promises'
import { createWidgetRoutes, widgetNetwork } from '../desktop/widget-network.mjs'
import { widgetService } from '../desktop/soundcloud.mjs'

const host = 'w.soundcloud.com'
function scriptStatus(port) {
  return new Promise((resolve, reject) => {
    const target = host + ':443'
    const req = request({
      host: '127.0.0.1',
      port,
      method: 'CONNECT',
      path: target,
      headers: { Host: target },
      signal: AbortSignal.timeout(14500),
      agent: false,
    })
    req.on('error', reject)
    req.on('connect', (res, socket, head) => {
      if (res.statusCode !== 200 || head.length) {
        socket.destroy()
        return reject(new Error('Connection refused'))
      }
      const web = tls({ socket, servername: host, rejectUnauthorized: true })
      let status = ''
      web.setTimeout(6500, () => web.destroy(new Error('Widget did not respond')))
      web.once('error', reject)
      web.once('secureConnect', () => {
        if (!web.authorized) return web.destroy(new Error('Certificate failed'))
        web.write('HEAD /player/api.js HTTP/1.1\r\nHost: ' + host + '\r\nConnection: close\r\n\r\n')
      })
      web.on('data', (chunk) => {
        status += chunk.toString('ascii')
        if (status.includes('\r\n')) {
          web.destroy()
          resolve(Number(status.split(' ')[1]))
        }
      })
      web.once('close', () => reject(new Error('No response status')))
    })
    req.end()
  })
}
async function run(assisted) {
  const temp = createServer()
  temp.listen(0, '127.0.0.1')
  await once(temp, 'listening')
  const port = temp.address().port
  await new Promise((resolve) => temp.close(resolve))
  // Simulate a missing local DNS answer inside this test instance only.
  const options = assisted
    ? {
        routes: createWidgetRoutes({ resolve: async () => [] }),
        direct: async () => {
          throw new Error('Simulated DNS miss')
        },
      }
    : {}
  const link = widgetNetwork(port, options)
  const service = widgetService(port, link)
  const ticket = randomUUID()
  try {
    await wait(50)
    const result = await link.check(assisted, randomUUID())
    const mode = assisted ? 'backup' : 'direct'
    console.log(mode, result)
    assert.equal(result.available, true)
    assert.equal(result.player, mode)
    const track = await service.actions.soundcloud(
      'https://soundcloud.com/forss/flickermood',
      ticket,
      assisted,
    )
    assert.equal(track.kind, 'tracks', track.error)
    assert.match(track.id, /^\d+$/)
    assert.equal(link.heartbeat(ticket).assisted, assisted)
    assert.equal(await scriptStatus(port), 200)
    console.log('PASS', mode, 'public oEmbed and authenticated HTTPS HEAD on official widget library')
  } finally {
    service.close()
  }
}
if (!process.argv.includes('--live')) throw Error('Use --live for official public metadata and TLS only')
let failed = false
for (const assisted of [false, true]) {
  if (process.argv.includes('--backup-only') && !assisted) continue
  if (process.argv.includes('--direct-only') && assisted) continue
  try {
    await run(assisted)
  } catch (e) {
    failed = true
    console.error('FAIL', assisted ? 'backup' : 'direct', e.code || e.name, String(e.message).slice(0, 120))
  }
}
if (failed) process.exitCode = 1
