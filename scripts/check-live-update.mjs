// Only the disposable Windows jobs in test-updater.yml may run the installed player.
import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { createHash } from 'node:crypto'
import { createReadStream, existsSync, readFileSync } from 'node:fs'
import { createServer } from 'node:net'
import { join } from 'node:path'
import { setTimeout as wait } from 'node:timers/promises'
import { chromium } from 'playwright-core'

const env = process.env
assert(process.platform === 'win32' && env.GITHUB_ACTIONS === 'true' && env.RUNNER_ENVIRONMENT === 'github-hosted')
assert(env.RUNNER_ARCH === 'X64' && ['auto', 'manual'].includes(env.UPDATE_MODE))
const auto = env.UPDATE_MODE === 'auto'
const app = join(env.LOCALAPPDATA, 'Programs', 'noctlume MSI', 'noctlume.exe')
const data = join(env.LOCALAPPDATA, 'nosociety-music')
const { version } = JSON.parse(readFileSync('package.json', 'utf8'))
assert.match(version, /^\d+\.\d+\.\d+$/)
assert(!existsSync(data), 'A clean profile is required')

async function checksum(path, expected) {
  const hash = createHash('sha256')
  for await (const chunk of createReadStream(path)) hash.update(chunk)
  assert.equal(hash.digest('hex'), expected.toLowerCase())
}

async function until(test, message, timeout = 180000) {
  const deadline = Date.now() + timeout
  while (Date.now() < deadline) {
    const result = await test()
    if (result) return result
    await wait(350)
  }
  throw Error(message)
}

const server = createServer()
await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve))
const port = server.address().port
await new Promise((resolve) => server.close(resolve))
const url = 'http://127.0.0.1:' + port
const player = (address) => /^https?:\/\/tauri\.localhost\//.test(address)
function start() {
  spawn(app, [], {
    env: {
      ...env,
      WEBVIEW2_USER_DATA_FOLDER: join(env.RUNNER_TEMP, 'noctlume-web'),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=' + port + ' --mute-audio',
    },
    stdio: 'ignore',
    windowsHide: true,
  }).on('exit', (code) => console.log('Launcher finished', code)).unref()
}

function stopped() {
  return execFileSync('pwsh', [
    '-NoProfile', '-Command', 'if (Get-Process noctlume -ErrorAction SilentlyContinue) { "running" } else { "stopped" }',
  ], { windowsHide: true, encoding: 'utf8' }).trim() === 'stopped'
}

async function settings(expected) {
  let probe = 'waiting'
  const started = Date.now()
  await until(async () => {
    if (Date.now() - started > 20000 && stopped()) {
      throw Error('Player exited before WebView2 started for ' + expected)
    }
    try {
      const response = await fetch(url + '/json/list', { signal: AbortSignal.timeout(1500) })
      const targets = await response.json()
      probe = 'targets=' + targets.length
      return targets.some((target) => player(target.url))
    } catch (e) {
      probe = e.cause?.code || e.name
      return false
    }
  }, 'WebView2 did not start for ' + expected, 55000).catch((err) => {
    console.log('WebView2 connection', probe, 'profile', existsSync(join(data, 'profile', 'v6')), 'web data', existsSync(join(env.RUNNER_TEMP, 'noctlume-web')))
    throw err
  })
  // WebView2 can advertise a target before its context is available to Playwright.
  let browser, page
  for (let attempt = 0; attempt < 3 && !page; attempt++) {
    await wait(450)
    browser = await chromium.connectOverCDP(url, { timeout: 30000 })
    for (let i = 0; i < 50 && !page; i++) {
      page = browser.contexts().flatMap((c) => c.pages()).find((p) => player(p.url()))
      if (!page) await wait(100)
    }
    if (!page) await browser.close()
  }
  assert(page, 'No player page')
  let errors = 0
  page.on('pageerror', () => errors++)
  page.setDefaultTimeout(45000)
  await page.locator('main').waitFor()
  assert.equal(await page.evaluate(() => window.__TAURI__.app.getVersion()), expected)
  await page.locator('aside .bottom').getByRole('button', { name: 'Настройки', exact: true }).click()
  await page.locator('.prefsNav nav').getByRole('button', { name: 'Хранилище', exact: true }).click()
  const body = page.locator('.prefBody')
  await body.getByRole('heading', { name: 'Приложение · ' + expected, exact: true }).waitFor()
  const checks = body.getByRole('switch', { name: 'Проверять обновления при запуске и раз в сутки' })
  const toggle = body.getByRole('switch', { name: 'Загружать автоматически и устанавливать при выходе' })
  await toggle.waitFor()
  const button = (name) => body.getByRole('button', { name, exact: true })
  const status = () => page.evaluate(() => window.music.call('updateStatus'))
  const close = page.locator('.windowBtns .stop')
  async function exit(action = close) {
    await action.click().catch((error) => { if (!page.isClosed()) throw error })
    await until(() => page.isClosed() && !browser.isConnected(), 'Player did not exit', 90000)
    assert.equal(errors, 0, 'Uncaught JavaScript errors during update')
  }
  console.log('Opened installed player', expected)
  return { body, checks, toggle, button, status, exit }
}

start()
const old = await settings('3.1.0')
assert.equal(await old.toggle.isChecked(), false)
if (auto) {
  // The actual startup timer triggers the download. Never click Check or Download here.
  await old.toggle.check()
} else {
  await old.checks.uncheck()
  await old.button('Проверить обновления').click()
  await old.button('Скачать обновление').click()
}
const install = old.button('Установить и перезапустить')
await until(async () => {
  if (await old.body.getByRole('alert').count()) {
    throw Error('Updater reported an error: ' + ((await old.status()).error || 'release check'))
  }
  return install.isVisible()
}, 'Update did not become ready', 600000)
const ready = await old.status()
assert(ready.supported && ready.phase === 'ready' && ready.version === version)
assert(ready.total > 0 && ready.received === ready.total)
assert.equal(ready.sha256.toLowerCase(), env.NOCTLUME_MSI_HASH.toLowerCase())
await checksum(join(data, 'updates', 'noctlume-' + version + '-x64.msi'), env.NOCTLUME_MSI_HASH)
console.log('Verified the downloaded MSI before installing', version, env.UPDATE_MODE)
await old.exit(auto ? undefined : install)
if (auto) {
  const receipt = join(data, 'updates', 'result')
  await until(() => existsSync(receipt), 'Installer did not report completion', 240000)
  assert.equal(readFileSync(receipt, 'utf8'), version + ' ok')
  await wait(2500)
  assert(stopped(), 'Automatic installation unexpectedly restarted the player')
  await checksum(app, env.PAYLOAD_SHA256)
  start()
}
// In manual mode only the installed helper can relaunch the player.
const current = await settings(version)
const result = await current.status()
assert(result.supported && result.phase === 'updated' && result.version === version)
assert.equal(await current.toggle.isChecked(), auto, 'Automatic update preference was lost')
assert.equal(await current.checks.isChecked(), auto, 'Startup check preference was lost')
await current.exit()
await until(stopped, 'Updated player is still running', 30000)
console.log('PASS', env.UPDATE_MODE, 'upgrade and retained preferences')
