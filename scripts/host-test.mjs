import { chromium } from 'playwright-core'
import { spawn } from 'node:child_process'
import { resolve, join } from 'node:path'
import { existsSync, mkdirSync } from 'node:fs'
import { setTimeout as wait } from 'node:timers/promises'
import { createServer } from 'node:net'
import assert from 'node:assert/strict'
export async function launch(test, opts = {}) {
  const root = resolve('.cache/v05/qa-' + (opts.profile || Date.now()))
  const path = resolve(opts.exe || 'release/noctlume-x64/noctlume.exe')
  mkdirSync(root, { recursive: true })
  const srv = createServer()
  await new Promise((ok) => srv.listen(0, '127.0.0.1', ok))
  const hosted = process.env.GITHUB_ACTIONS === 'true' &&
    process.env.RUNNER_ENVIRONMENT === 'github-hosted' && process.env.NOCTLUME_HOSTED_TEST_PORT
  const port = hosted ? Number(hosted) : srv.address().port
  await new Promise((ok) => srv.close(ok))
  assert(Number.isInteger(port) && port > 1024 && port <= 65535)
  const env = {
    ...process.env,
    LOCALAPPDATA: root,
    APPDATA: root,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=' + port + ' --mute-audio',
    WEBVIEW2_USER_DATA_FOLDER: join(root, 'web'),
  }
  if (opts.defaultDir) delete env.WEBVIEW2_USER_DATA_FOLDER
  if (opts.blockWidgetNetwork)
    env.WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS += ' --host-resolver-rules="MAP *.soundcloud.com ~NOTFOUND, MAP *.sndcdn.com ~NOTFOUND"'
  if (opts.fixed)
    env.WEBVIEW2_BROWSER_EXECUTABLE_FOLDER = resolve(
      '.cache/v05/edge/Microsoft.WebView2.FixedVersionRuntime.159.0.4402.78.x64',
    )
  const child = spawn(path, [], { env, windowsHide: true, stdio: 'ignore' })
  let browser, p
  try {
    const url = 'http://127.0.0.1:' + port
    // The Portable launcher first expands ~700 MiB, which can exceed 45 s on a busy disk.
    const deadline = Date.now() + (opts.packaged || /(Portable|Offline)\.exe$/i.test(path) ? 180000 : 45000)
    let ready = false
    let transport = 'not connected'
    let targets = 0
    while (Date.now() < deadline) {
      try {
        const r = await fetch(url + '/json/list', { signal: AbortSignal.timeout(2500) })
        transport = r.status
        const list = await r.json()
        targets = list.length
        if (list.some((x) => x.url?.includes('tauri.localhost'))) {
          ready = true
          break
        }
      } catch (error) {
        transport = error.cause?.code || error.name
      }
      await wait(250)
    }
    if (!ready) {
      const data = join(root, 'nosociety-music')
      // Report startup milestones without dumping target URLs, profile contents or arguments.
      console.error('WebView2 startup diagnostics', {
        exit: child.exitCode,
        signal: child.signalCode,
        transport,
        targets,
        runtime: existsSync(join(path, '..', 'service.cjs')),
        expanded: existsSync(join(data, 'runtime')),
        appStarted: existsSync(join(data, 'profile', 'v5')),
        web: existsSync(env.WEBVIEW2_USER_DATA_FOLDER || join(data, 'profile', 'v5', 'web')),
        sqlite: existsSync(join(data, 'profile', 'v6', 'device.sqlite3')),
      })
    }
    assert(ready, 'WebView did not start in the isolated profile')
    // WebView2 can advertise its first target before the CDP context is attached.
    for (let attempt = 0; attempt < 3 && !p; attempt++) {
      await wait(450)
      browser = await chromium.connectOverCDP(url)
      for (let i = 0; i < 50; i++) {
        p = browser
          .contexts()
          .flatMap((c) => c.pages())
          .find((page) => page.url().includes('tauri.localhost'))
        if (p) break
        await wait(100)
      }
      if (!p) await browser.close()
    }
    assert(p, 'WebView not found')
    const errors = []
    p.on('pageerror', (e) => errors.push(e.message.split('http')[0].slice(0, 120)))
    p.setDefaultTimeout(9000)
    await p.waitForSelector('main', { timeout: 60000 })
    await test(p, p.context(), root, child.pid)
    assert.deepEqual(errors, [])
  } finally {
    if (p && !p.isClosed())
      await p
        .evaluate(async () => {
          await window.music.call('tray', false)
          await window.music.call('window', 'close')
        })
        .catch(() => {})
    await browser?.close()
    // WebView2 can keep the profile open after the native window disappears.
    // Wait for this isolated process to exit before opening another instance.
    for(let i=0;i<60 && child.exitCode===null && !child.signalCode;i++)await wait(100)
    if(child.exitCode===null && !child.signalCode) {
      child.kill()
      await new Promise(resolve=>{if(child.exitCode!==null||child.signalCode)return resolve();child.once('exit',resolve)})
    }
    await wait(1600)
  }
}

// Await the resolved boolean from IPC instead of testing a Promise for truthiness.
export async function waitForHost(page, predicate, arg, { timeout = 9000 } = {}) {
  const end = Date.now() + timeout
  do {
    if ((await page.evaluate(predicate, arg)) === true) return
    await page.waitForTimeout(100)
  } while (Date.now() < end)
  throw new Error('Host state did not reach the expected value')
}
