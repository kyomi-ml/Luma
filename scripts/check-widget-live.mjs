// Manual smoke only. Public oEmbed metadata and HEAD for the widget library, optional controls.
// No user session, account, media, changes to OS networking or audio output.
import { strict as assert } from 'node:assert'
import { randomUUID } from 'node:crypto'
import { once } from 'node:events'
import { readFileSync } from 'node:fs'
import { createServer } from 'node:net'
import { request } from 'node:http'
import { connect as tls } from 'node:tls'
import { setTimeout as wait } from 'node:timers/promises'
import { createWidgetRoutes, widgetNetwork } from '../desktop/widget-network.mjs'
import { widgetService } from '../desktop/soundcloud.mjs'
import { soundCloudFrame } from '../src/soundcloud.mjs'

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
// Verify the real frame can load its controls through the application's PAC.
// Only the widget document, its JS/CSS and its public metadata may load.
// No playback, images, comments, media, tracking pixels or persistent profile.
async function render(port, track) {
  const { chromium } = await import('playwright-core')
  const pac = readFileSync(new URL('../src-tauri/src/widget.pac', import.meta.url), 'utf8').replace(
    '{{PORT}}',
    String(port),
  )
  const browser = await chromium.launch({
    channel: 'chrome',
    headless: true,
    args: [
      '--disable-gpu',
      '--mute-audio',
      '--disable-background-networking',
      '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1',
      '--proxy-pac-url=data:application/x-ns-proxy-autoconfig;base64,' + Buffer.from(pac).toString('base64'),
    ],
  })
  try {
    const origin = 'https://tauri.localhost/'
    const target = soundCloudFrame(track)
    assert.ok(target)
    const page = await browser.newPage({ serviceWorkers: 'block', viewport: { width: 720, height: 340 } })
    await page.routeWebSocket('**/*', (socket) => socket.close())
    await page.route('**/*', (route) => {
      const req = route.request()
      const url = new URL(req.url())
      if (url.href === origin)
        return route.fulfill({
          contentType: 'text/html',
          body: `<!doctype html><meta charset="utf-8">
              <iframe width="640" height="166" sandbox="allow-scripts allow-same-origin"
                referrerpolicy="no-referrer"
                allow="autoplay 'none'; clipboard-read 'none'; clipboard-write 'none'; camera 'none'; microphone 'none'; geolocation 'none'"></iframe>`,
        })
      if (req.method() !== 'GET' || url.protocol !== 'https:' || url.port) return route.abort()
      const type = req.resourceType()
      if (type === 'document' && url.href === target) return route.continue()
      if (
        url.hostname === 'widget.sndcdn.com' &&
        ['script', 'stylesheet'].includes(type) &&
        /\.(?:css|js)$/.test(url.pathname)
      )
        return route.continue()
      if (
        url.hostname === 'api-widget.soundcloud.com' &&
        url.pathname === '/resolve' &&
        ['xhr', 'fetch'].includes(type)
      )
        return route.continue()
      return route.abort()
    })
    await page.goto(origin)
    await page.locator('iframe').evaluate((node, src) => {
      node.src = src
    }, target)
    const frame = page.frameLocator('iframe')
    const body = frame.locator('body')
    // Keep diagnostics free of session parameters and third-party request URLs.
    await frame
      .getByText(/flickermood/i)
      .filter({ visible: true })
      .first()
      .waitFor({ state: 'visible', timeout: 18000 })
    await body
      .locator('button,[role=button]')
      .filter({ visible: true })
      .first()
      .waitFor({ state: 'visible', timeout: 4000 })
    assert.equal(
      await body.evaluate((node) =>
        Array.from(node.querySelectorAll('audio,video')).some((media) => !media.paused),
      ),
      false,
    )
  } finally {
    await browser.close()
  }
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
    for (const part of ['metadata', 'player', 'api', 'assets'])
      assert.equal(result[part], mode, 'Expected a working route to ' + part)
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
    if (process.argv.includes('--render')) {
      await render(port, track)
      assert.deepEqual(link.heartbeat(ticket), { assisted, available: true })
      console.log('PASS', mode, 'public title and controls inside the official widget, no media')
    }
  } finally {
    service.close()
  }
}
if (!process.argv.includes('--live')) throw Error('Use --live for official public metadata and TLS checks')
let failed = false
for (const assisted of [false, true]) {
  if (process.argv.includes('--backup-only') && !assisted) continue
  if (process.argv.includes('--direct-only') && assisted) continue
  try {
    await run(assisted)
  } catch (e) {
    failed = true
    console.error(
      'FAIL',
      assisted ? 'backup' : 'direct',
      e.code || e.name,
      String(e.message)
        .split('\n')[0]
        .replace(/https?:\S+/g, '<url>')
        .slice(0, 120),
    )
  }
}
if (failed) process.exitCode = 1
