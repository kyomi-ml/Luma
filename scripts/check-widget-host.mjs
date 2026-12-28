import assert from 'node:assert/strict'
import { launch } from './host-test.mjs'

await launch(
  async (page, context) => {
    const widgetTarget = 'https://w.soundcloud.com/player/noctlume-test'
    page.on('console', (message) => {
      if (message.type() === 'error')
        console.log('Sandbox console', message.text().split('https:')[0].slice(0, 100))
    })
    page.on('requestfailed', (request) => {
      if (request.url() === widgetTarget) denied = request.failure()?.errorText
    })
    let denied
    const gate = await page.evaluate(() => window.music.call('widgetRouting'))
    assert.equal(typeof gate, 'boolean')
    // The host resolver rules in the test process forbid any real widget or
    // CDN traffic. The embedded browser should reach only its closed local gate.
    if (gate) {
      await page.evaluate((url) => {
        const node = document.createElement('iframe')
        node.hidden = true
        node.id = 'widget-denied'
        node.src = url
        document.body.appendChild(node)
      }, widgetTarget)
      for (let n = 0; n < 36 && !denied; n++) await page.waitForTimeout(100)
      await page.evaluate(() => document.getElementById('widget-denied').remove())
      console.log('Widget before authorization', denied)
      assert.match(denied || '', /TUNNEL_CONNECTION_FAILED|PROXY_CONNECTION_FAILED/)
    } else {
      console.log('SKIP local gate, WebView2 uses system settings')
    }
    const memory = await page.evaluate(() => window.music.call('rendererMemory'))
    assert.deepEqual(Object.keys(memory).sort(), ['browserBytes', 'gpuProcessBytes', 'rendererBytes'])
    assert.ok(memory.rendererBytes > 0 && memory.browserBytes > 0, JSON.stringify(memory))
    console.log(
      'PASS WebView2 memory, MiB',
      Object.values(memory).map((x) => (x ? Math.round(x / 1048576) : null)),
    )
    const frames = []
    await context.route('https://w.soundcloud.com/**', (r) => {
      frames.push(r.request().url())
      return r.fulfill({ contentType: 'text/html', body: '<!doctype html><button>Widget test</button>' })
    })
    await page.addInitScript(() => {
      if (window !== window.top) return
      let bridge
      Object.defineProperty(window, 'music', {
        get: () => bridge,
        set: (api) => {
          bridge = {
            ...api,
            call(name, ...args) {
              if (name === 'soundcloudStatus') return Promise.resolve({ assisted: false, available: true })
              if (name === 'soundcloud') return Promise.resolve({ kind: 'tracks', url: args[0], id: '400' })
              if (name === 'open') return Promise.reject(Error('External browser disabled during test'))
              return api.call(name, ...args)
            },
          }
        },
      })
    })
    await page.reload()
    await page.locator('.shell').waitFor()
    const input = page.locator('.bar .search input')
    await input.fill('https://soundcloud.com/test-account/test-recording?si=discard')
    await input.press('Enter')
    const panel = page.locator('.scPanel')
    await panel.locator('.scField input').waitFor()
    assert.deepEqual(frames, [])
    await panel.locator('button[type=submit]').click()
    const iframe = panel.frameLocator('iframe')
    await iframe.getByRole('button', { name: 'Widget test' }).waitFor()
    assert.equal(frames.length, 1)
    assert.equal(new URL(frames[0]).searchParams.get('auto_play'), 'false')
    const permissions = await iframe.getByRole('button').evaluate(async () => {
      let access = false
      try {
        access = !!parent.document.body
      } catch {}
      let result = 'absent'
      if (window.__TAURI__?.core?.invoke) {
        result = await Promise.race([
          window.__TAURI__.core.invoke('music', { name: 'rendererMemory', args: [] }).then(
            () => 'allowed',
            () => 'denied',
          ),
          new Promise((resolve) => setTimeout(() => resolve('blocked'), 1800)),
        ])
      }
      return { access, music: !!window.music, result }
    })
    console.log('Isolated frame rights', permissions)
    assert.equal(
      permissions.music || permissions.access || permissions.result === 'allowed',
      false,
      'Widget has no native privileges',
    )
    await panel.locator('.scHeader button').click()
    await panel.locator('iframe').waitFor({ state: 'detached' })
    assert.equal(await panel.locator('.scField input').evaluate((el) => el === document.activeElement), true)
    console.log(
      'PASS WebView2 sandboxed iframe, explicit open and close, no external audio or remote content',
    )
  },
  { exe: process.env.TEST_EXE, blockWidgetNetwork: true },
)
