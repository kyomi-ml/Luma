// Manual release check only. No account data, code, cookies, or provider page enter the test.
import { execFileSync } from 'node:child_process'
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, statSync } from 'node:fs'
import { basename, dirname, join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { parseArgs } from 'node:util'

const button = (scope, name) => scope.getByRole('button', { name })
const signIn = /^(Войти по коду|Sign in with a code)$/
const signOut = /^(Выйти|Sign out)$/

export function options(args, exe) {
  const { values } = parseArgs({
    args,
    options: { exe: { type: 'string' }, interactive: { type: 'boolean' } },
  })
  const file = values.exe ?? exe
  if (!file || !/^noctlume(?:-\d+\.\d+\.\d+-Portable)?\.exe$/i.test(basename(file))) throw Error()
  return { exe: resolve(file), interactive: values.interactive === true }
}

// Host state is reduced to a boolean inside the WebView, including on timeout.
// restore() may return a cached offline identity before the online session is verified.
export async function account(p, online, timeout = 30000) {
  // waitForFunction can accept the Promise itself as truthy even when it
  // resolves to false. Check the resolved primitive on the Node side.
  const deadline = Date.now() + timeout
  do {
    const matched = await p.evaluate(async (expected) => {
      const value = await window.music.call('account')
      return expected ? Boolean(value?.uid && !value.offline) : value === null
    }, online)
    if (matched === true) return
    await p.waitForTimeout(Math.min(500, Math.max(0, deadline - Date.now())))
  } while (Date.now() < deadline)
  throw Error('Session status mismatch')
}

async function settings(p, online) {
  await p.locator('.homeView').waitFor({ timeout: 45000 })
  await button(p.locator('aside .bottom'), /^(Настройки|Settings)$/).click()
  await button(p.locator('.prefsNav nav'), /^(Аккаунт|Account)$/).click()
  const action = button(p.locator('.prefBody'), online ? signOut : signIn)
  await action.waitFor()
  return action
}

// 'run' reopens the same isolated Windows profile each time. The unit test
// supplies a browser fixture instead. Never pass Playwright errors to report().
export async function flow(run, interactive, report, timeout = 330000) {
  await run(async (p) => {
    await account(p, false)
    const start = await settings(p, false)
    await start.click()
    await p.waitForFunction(
      () => {
        const shown = (el) => !!el?.getClientRects().length && getComputedStyle(el).visibility === 'visible'
        const dialog = document.querySelector('dialog[open]')
        const copy = dialog?.querySelector('.auth button.code')
        const buttons = [...(dialog?.querySelectorAll('button') || [])]
        const open = buttons.some((el) => shown(el) && /^(Открыть Яндекс|Open Yandex)$/.test(el.innerText.trim()))
        return shown(copy) && open && !copy.disabled && !!copy.textContent.trim()
      },
      null,
      { timeout: 35000 },
    )
    report('PASS device prompt')
    if (!interactive) {
      await p.keyboard.press('Escape')
      await p.locator('dialog[open]').waitFor({ state: 'hidden' })
      await account(p, false)
      await start.waitFor()
      report('PASS prompt cancelled, still signed out')
      return
    }
    report('Confirm in Yandex in your own browser. Never send the code here.')
    await p.locator('.auth').waitFor({ state: 'hidden', timeout })
    // Profiles.transition reloads the document on login and logout.
    await p.locator('.homeView').waitFor({ timeout: 30000 })
    await account(p, true)
    report('PASS online session')
  }, interactive)
  if (!interactive) return
  await run(async (p) => {
    const logout = await settings(p, true)
    await account(p, true, 60000)
    report('PASS online session restored after restart')
    await logout.click()
    await p.locator('.homeView').waitFor({ timeout: 30000 })
    await account(p, false)
    report('PASS signed out')
  }, false)
  await run(async (p) => {
    await settings(p, false)
    await account(p, false)
    report('PASS still signed out after restart')
  }, false)
}

async function main() {
  let phase = 'arguments or environment'
  try {
    const { exe, interactive } = options(process.argv.slice(2), process.env.TEST_EXE)
    if (process.platform !== 'win32' || !statSync(exe).isFile()) throw Error()
    if (process.env.DEBUG || process.env.PWDEBUG || process.env.NODE_DEBUG || process.env.DEBUG_FILE) throw Error()
    const { version } = JSON.parse(readFileSync('package.json', 'utf8'))
    const { launch } = await import(pathToFileURL(resolve('scripts/host-test.mjs')))
    phase = 'another player open or process check unavailable'
    execFileSync(
      join(process.env.SystemRoot, 'System32/WindowsPowerShell/v1.0/powershell.exe'),
      [
        '-NoProfile',
        '-NonInteractive',
        '-Command',
        'if (Get-Process -Name noctlume,noctlume-*-Portable -ErrorAction SilentlyContinue) { exit 1 }; exit 0',
      ],
      { windowsHide: true, stdio: 'ignore', timeout: 10000 },
    )
    phase = 'isolated profile'
    const base = resolve('.cache/v05')
    mkdirSync(base, { recursive: true })
    if (realpathSync(base) !== join(realpathSync('.'), '.cache', 'v05')) throw Error()
    const root = mkdtempSync(join(base, 'qa-login-'))
    const id = lstatSync(root, { bigint: true })
    const profile = basename(root).slice('qa-'.length)
    const data = join(root, 'nosociety-music/profile')
    const session = join(data, 'v5/session.bin')
    let pass = 0
    try {
      await flow(
        async (test, signedIn) => {
          phase = ['guest launch or device prompt', 'session restore or logout', 'restart after logout'][pass++]
          await launch(
            async (p, _context, folder) => {
              if (folder !== root || !existsSync(join(data, 'v6/device.sqlite3'))) throw Error()
              if (!(await p.evaluate(async (wanted) => (await window.__TAURI__.app.getVersion()) === wanted, version)))
                throw Error()
              if (existsSync(session) !== (pass === 2)) throw Error()
              await test(p)
            },
            { exe, profile, defaultDir: true, packaged: true },
          )
          if (existsSync(session) !== signedIn) throw Error()
        },
        interactive,
        (message) => console.log(message),
      )
    } finally {
      const failedAt = phase
      phase = 'isolated profile cleanup'
      const current = lstatSync(root, { bigint: true })
      if (
        dirname(root) !== base ||
        !/^qa-login-[A-Za-z0-9]{6}$/.test(basename(root)) ||
        realpathSync(root) !== root ||
        !current.isDirectory() ||
        id.dev !== current.dev ||
        id.ino !== current.ino
      )
        throw Error()
      rmSync(root, { recursive: true, maxRetries: 8, retryDelay: 300 })
      phase = failedAt
    }
    console.log(interactive ? 'PASS interactive login lifecycle' : 'PASS prompt only, no live confirmation')
  } catch {
    // Playwright diagnostics may include DOM text. Log only fixed stage names.
    console.error('FAIL', phase)
    process.exitCode = 1
  }
}

if (import.meta.main) await main()
