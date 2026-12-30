import { chromium } from 'playwright-core'
import { strict as assert } from 'node:assert'
import { resolve, sep } from 'node:path'
import { checkWidgetFlow } from './widget-flow.mjs'

// Run after the Vite build. The browser receives a synthetic Tauri bridge and no external network.
const browser = await chromium.launch({ ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }), headless: true, args: ['--mute-audio'] })
const origin = 'http://127.0.0.1:48245'
const root = resolve('dist')
const errors = []
try {
  const p = await browser.newPage({ viewport: { width: 1330, height: 875 } })
  p.setDefaultTimeout(7500)
  p.on('pageerror', (error) => {
    errors.push(error.message)
    console.error(error.message)
  })
  await p.route('**/*', async (route) => {
    const url = new URL(route.request().url())
    const file = resolve(root, url.pathname === '/' ? 'index.html' : url.pathname.slice(1))
    if (url.origin !== origin || !file.startsWith(root + sep)) return route.abort()
    try {
      await route.fulfill({ path: file })
    } catch {
      await route.abort()
    }
  })
  await p.addInitScript(() => {
    const profile = { epoch: 1, name: 'Тест', unowned: [], groups: {}, shared: [], people: [] }
    const state = (window.fixture = { settings: { sounds: false, updates: false } })
    const opened = new URL(location.href).searchParams.has('existing')
    window.__TAURI__ = {
      window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
      event: { listen() {} },
      core: {
        async invoke(method, { name, args }) {
          switch (name) {
            case 'profileOpen':
              return opened || args.length ? profile : { needSnapshot: true }
            case 'storageRead':
              return structuredClone(state)
            case 'storageWrite':
              Object.assign(state, args[0].value)
              return
            case 'versions':
              return { tracks: {}, albums: {}, count: 0 }
            case 'chart':
              return []
            case 'device':
              return { id: '', name: 'Тест' }
            case 'cloud':
              return { connected: false, cached: [], local: [] }
            case 'exportPrefs':
              window.savedLayout = args
              return true
            case 'importPrefs':
              return window.testLayout
            case 'login':
              throw Error('No login during onboarding')
            default:
              return null
          }
        },
      },
    }
  })
  const button = (name) => p.getByRole('button', { name, exact: true })
  const first = (name) => p.locator('.homeStart').getByRole('button', { name, exact: true })
  const visible = async () => {
    await p.goto(origin)
    await p.locator('.homeStart').waitFor()
    assert.equal(await p.locator('dialog[open]').count(), 0)
  }
  await p.goto(origin + '/?existing')
  await p.locator('.homeView').waitFor()
  assert.equal(await p.locator('.homeStart').count(), 0)
  await checkWidgetFlow(p)
  await visible()
  for (const [width, height] of [
    [1330, 875],
    [860, 620],
    [390, 844],
    [320, 680],
  ]) {
    await p.setViewportSize({ width, height })
    await p.waitForTimeout(140)
    assert(
      await p
        .locator('.homeStart')
        .evaluate(
          (n) =>
            n.scrollWidth <= n.clientWidth + 1 &&
            [...n.querySelectorAll('button')].every(
              (b) => b.getBoundingClientRect().right <= n.getBoundingClientRect().right,
            ),
        ),
    )
  }
  await p.setViewportSize({ width: 1330, height: 875 })
  await first('Мои файлы').click()
  await p.locator('.folderTools').waitFor()
  assert(await p.locator('[data-start-action]').evaluate((n) => document.activeElement === n))
  assert.equal(await p.locator('dialog[open]').count(), 0)
  await visible()
  await first('Яндекс Музыка').click()
  await p.locator('.prefBody').waitFor()
  assert(await p.locator('[data-start-action]').evaluate((n) => document.activeElement === n))
  assert.equal(await p.locator('dialog[open]').count(), 0)
  await p.emulateMedia({ reducedMotion: 'reduce' })
  await visible()
  await p.locator('.shell[data-still]').waitFor()
  await first('Пропустить').press('Enter')
  await p.locator('.homeStart').waitFor({ state: 'hidden' })
  assert(await p.locator('.customButton').evaluate((n) => document.activeElement === n))
  await button('Настроить главную').press('Enter')
  await p.locator('.customize').waitFor()
  assert(await p.getByLabel('Стартовый раздел').evaluate((n) => document.activeElement === n))
  await button('Экспорт раскладки').click()
  await p.waitForFunction(() => window.savedLayout)
  await p.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'Экспорт раскладки')
  const [serialized, name] = await p.evaluate(() => window.savedLayout)
  assert.equal(name, 'home')
  const data = JSON.parse(serialized)
  assert.equal(data.type, 'noctlume.home')
  await p.evaluate((v) => {
    window.testLayout = { ...v, extra: 'unexpected' }
  }, data)
  await button('Импорт раскладки').click()
  await p
    .locator('.layoutTransfer')
    .getByText(/Некорректная/)
    .waitFor()
  await p.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'Импорт раскладки')
  assert.equal(await p.locator('.hero').count(), 1)
  await p.evaluate((v) => {
    window.testLayout = { ...v, hidden: ['wave'] }
  }, data)
  await button('Импорт раскладки').click()
  await p.locator('.hero').waitFor({ state: 'hidden' })
  assert.equal(await p.evaluate(() => window.fixture.homeLayout), undefined)
  await button('Отмена').click()
  await p.locator('.hero').waitFor()
  await button('Настроить главную').click()
  await button('Импорт раскладки').click()
  await p.locator('.hero').waitFor({ state: 'hidden' })
  await button('Готово').click()
  await p.waitForFunction(() => window.fixture.homeLayout?.hidden.includes('wave'))
  assert.deepEqual(errors, [])
  console.log(
    'PASS home preview, keyboard, navigation, reduced motion, narrow layouts, import, cancel and apply',
  )
} finally {
  await browser.close()
}
