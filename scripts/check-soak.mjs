// Same UX probe in two hosts. Default: TEST_EXE via isolated WebView2, twice.
// --web: Chrome, static dist, synthetic in-memory storage, never starts the Windows app.
import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { appendFileSync, mkdirSync, statSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { chromium } from 'playwright-core'
import { launch } from './host-test.mjs'
import { origin, serve } from './web-audio-fixture.mjs'

const { values: opts } = parseArgs({
  options: {
    web: { type: 'boolean' },
    seconds: { type: 'string', default: '30' },
    checkpoint: { type: 'string', default: '30' },
  },
})
function seconds(value, max) {
  const n = Number(value)
  assert(Number.isSafeInteger(n) && n >= 5 && n <= max, 'Expected whole seconds between 5 and ' + max)
  return n
}
const duration = seconds(opts.seconds, 7 * 86400)
const interval = seconds(opts.checkpoint, 300)
const profile = 'soak-' + randomUUID()
const exe = process.env.TEST_EXE
if (!opts.web) {
  assert(exe && /\.exe$/i.test(exe) && statSync(exe).isFile(), 'Set TEST_EXE to the packaged player')
  assert(!/-(Setup|Uninstall)\.exe$/i.test(exe), 'Use the player, not an installer')
}
const out = resolve('.cache/soak')
mkdirSync(out, { recursive: true })
const report = join(out, profile + '.jsonl')
const started = performance.now()
let stage = 'starting'
function record(event, data) {
  const row = JSON.stringify({
    event,
    at: new Date().toISOString(),
    elapsedMs: Math.round(performance.now() - started),
    ...data,
  })
  appendFileSync(report, row + '\n')
  console.log(row)
}

// The guest's first boot uses the normal host. After reload leave local storage,
// device and window calls native, stub the chart and stop unexpected online operations.
function isolate() {
  let bridge
  window.soakBlocked = 0
  window.soakStorageErrors = 0
  window.addEventListener('storage-full', () => window.soakStorageErrors++)
  Object.defineProperty(window, 'music', {
    get: () => bridge,
    set(api) {
      bridge = {
        ...api,
        async call(op, ...args) {
          if (op === 'chart') return []
          // Keep the host tray, media session and update/account checks inert in both fixtures.
          if (['presence', 'trayUpdate', 'mediaSync', 'updateStatus', 'refresh'].includes(op)) return
          if (
            ![
              'profileOpen',
              'storageMount',
              'storageRead',
              'storageWrite',
              'account',
              'device',
              'libraryStatus',
              'tray',
              'window',
              'exitAfterSave',
              'showSaveError',
              'versions',
            ].includes(op)
          ) {
            window.soakBlocked++
            throw Error('Unexpected non-fixture operation')
          }
          return api.call(op, ...args)
        },
      }
    },
  })
}

async function synthetic(browser, test, store) {
  const page = await browser.newPage({ viewport: { width: 1330, height: 875 }, serviceWorkers: 'block' })
  try {
    page.setDefaultTimeout(9000)
    await page.route('**/*', serve)
    await page.routeWebSocket('**/*', (socket) => socket.close())
    await page.exposeFunction('soakStore', (patch) => {
      if (patch) Object.assign(store, patch)
      return store
    })
    await page.addInitScript(() => {
      window.__TAURI__ = {
        window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
        event: { listen() {} },
        core: {
          async invoke(method, { name, args }) {
            switch (name) {
              case 'init':
                return location.origin + '/'
              case 'profileOpen':
                return { epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [] }
              case 'storageRead':
                return window.soakStore()
              case 'storageWrite':
                await window.soakStore(args[0].value)
                return
              case 'device':
                return { id: '', name: 'Test' }
              case 'versions':
                return { albums: {}, tracks: {}, count: 0 }
              case 'chart':
                return []
              default:
                return null
            }
          },
        },
      }
    })
    await page.goto(origin)
    await page.locator('main').waitFor()
    await test(page)
  } finally {
    await page.close()
  }
}

const errors = { page: 0, console: 0, network: 0, crashes: 0 }
function watch(page) {
  page.on('pageerror', () => errors.page++)
  page.on('crash', () => errors.crashes++)
  page.on('console', (message) => {
    if (message.type() === 'error') errors.console++
  })
}
async function clean(page) {
  assert.deepEqual(errors, { page: 0, console: 0, network: 0, crashes: 0 })
  assert.deepEqual(await page.evaluate(() => [window.soakBlocked, window.soakStorageErrors]), [0, 0])
  assert.equal(await page.locator('dialog[open]').count(), 0, 'Unexpected blocking dialog')
}

const count = 256
async function prepare(page) {
  assert.equal(
    await page.evaluate(async () => !!(await window.music.call('account'))),
    false,
    'Expected a guest profile',
  )
  let bootCovers = 0, boot = true
  if (!opts.web) {
    page.once('framenavigated', () => { boot = false })
    await page.route(
      /^https?:\/\/(?!tauri\.localhost\b|ipc\.localhost\b|127\.0\.0\.1\b|localhost\b)/i,
      (route) => {
        // A live guest chart can finish after CDP attaches. Isolate only that
        // first document. After reload every external request fails the test.
        const req = route.request()
        if (boot && req.resourceType() === 'image' && new URL(req.url()).origin === 'https://avatars.yandex.net') {
          bootCovers++
          return route.fulfill({ contentType: 'image/svg+xml', body: '<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>' })
        }
        errors.network++
        return route.abort()
      },
    )
    await page.routeWebSocket('**/*', (socket) => {
      errors.network++
      socket.close()
    })
  }
  await page.addInitScript(isolate)
  const fresh = await page.evaluate(async (n) => {
    const old = await window.music.call('storageRead')
    if (old.files?.length || old.lists?.length || old.queue?.length || old.history?.length) return false
    const files = Array.from({ length: n }, (_, i) => ({
      id: 'local-fixture-' + i,
      file: 'fixture-' + i,
      title: 'Sample ' + i,
      artist: 'Test ' + (i % 8),
      album: 'Album ' + Math.floor(i / 8),
      trackNumber: 1 + (i % 8),
      seconds: 20,
    }))
    await window.music.call('storageWrite', {
      files,
      volume: 0,
      homeLayout: { start: 'home' },
      settings: {
        language: 'ru',
        sounds: false,
        tray: false,
        autoplay: false,
        originals: false,
        updates: false,
        keysOn: false,
        discord: false,
        privateMode: true,
        motion: true,
      },
    })
    return true
  }, count)
  assert(fresh, 'Expected a new empty QA profile')
  await page.reload()
  if (!opts.web) {
    assert.equal(boot, false)
    record('boot', { bootCovers })
  }
  await page.locator('.libraryTabs').waitFor()
  watch(page)
  const tabs = page.locator('.libraryTabs').getByRole('radio')
  assert.deepEqual(await tabs.evaluateAll((items) => items.map((item) => item.getAttribute('aria-label'))), [
    'Главная', 'Поиск', 'Медиатека', 'Мне нравится', 'Плейлисты', 'История', 'Мои файлы',
  ])
  await tabs.nth(1).click()
  await page.getByText('Поисковый запрос остаётся на этом компьютере.', { exact: true }).waitFor()
  await tabs.nth(0).click()
  await page.waitForTimeout(750)
  await clean(page)
  return tabs
}

const round = (value) => Math.round(value * 10) / 10
function describe(samples) {
  assert(samples.length)
  samples.sort((a, b) => a - b)
  return {
    n: samples.length,
    median: round(samples[Math.floor((samples.length - 1) / 2)]),
    p95: round(samples[Math.ceil(samples.length * 0.95) - 1]),
    max: round(samples.at(-1)),
  }
}
async function memory(cdp, collect = false) {
  if (collect) await cdp.send('HeapProfiler.collectGarbage')
  const { usedSize, totalSize } = await cdp.send('Runtime.getHeapUsage')
  const { documents, nodes, jsEventListeners } = await cdp.send('Memory.getDOMCounters')
  return {
    usedMiB: round(usedSize / 1048576),
    totalMiB: round(totalSize / 1048576),
    documents,
    nodes,
    jsEventListeners,
  }
}

// Bound all per-frame data and release the JSHandle on every visit.
async function visit(page, tabs, i) {
  const trace = await page.evaluateHandle((index) => {
    const root = document.querySelector('.libraryTabs')
    const tab = root.querySelectorAll('[role=radio]')[index]
    const metrics = {
      deltas: [],
      selectedMs: null,
      inputMs: null,
      hidden: document.hidden,
      lastMovingMs: 0,
      elapsed: 0,
      driftPx: 0,
    }
    const lens = index === 0 && root.querySelector('[data-glass-base]')
    let frame, last, start
    function step(t) {
      const elapsed = performance.now() - start
      metrics.elapsed = elapsed
      if (last !== undefined) metrics.deltas.push(t - last)
      last = t
      if (document.hidden) metrics.hidden = true
      if (tab.getAttribute('aria-checked') === 'true' && metrics.selectedMs === null)
        metrics.selectedMs = elapsed
      if (root.hasAttribute('data-glass-moving')) {
        metrics.lastMovingMs = elapsed
        metrics.driftPx = 0
      } else if (lens && metrics.selectedMs !== null && elapsed > 600) {
        const base = lens.getBoundingClientRect()
        const target = tab.getBoundingClientRect()
        if (base.height)
          metrics.driftPx = Math.max(
            metrics.driftPx,
            Math.abs((base.top + base.bottom - target.top - target.bottom) / 2),
          )
      }
      frame = requestAnimationFrame(step)
    }
    function begin(event) {
      start = event.timeStamp
      metrics.inputMs = performance.now() - start
      frame = requestAnimationFrame(step)
    }
    root.addEventListener('pointerdown', begin, { once: true, capture: true })
    return () => {
      root.removeEventListener('pointerdown', begin, true)
      cancelAnimationFrame(frame)
      return metrics
    }
  }, i)
  let result
  try {
    await tabs.nth(i).click()
    await page.waitForTimeout(i === 0 ? 1750 : 600)
  } finally {
    try {
      result = await trace.evaluate((read) => read())
    } finally {
      await trace.dispose()
    }
  }
  assert(!result.hidden, 'The WebView was hidden during the sample')
  assert(
    result.inputMs !== null && result.selectedMs !== null && result.deltas.length > 1,
    'No measured tab transition',
  )
  assert.equal(await tabs.nth(i).getAttribute('aria-checked'), 'true')
  if (i === 0) {
    assert(result.elapsed - result.lastMovingMs >= 1000, 'Less than one second settled on Home')
    assert(result.driftPx < 1, 'Home lens is off center')
    await page.locator('.homeView').waitFor()
  }
  if (i === 6) {
    const mounted = await page.locator('main .track').count()
    assert(mounted > 0 && mounted < count, 'File list did not render a bounded viewport')
  }
  return result
}

async function run(page) {
  stage = 'setup'
  const tabs = await prepare(page)
  const cdp = await page.context().newCDPSession(page)
  try {
    const baseline = await memory(cdp, true)
    record('baseline', { memory: baseline, viewport: await page.evaluate(() => [innerWidth, innerHeight]) })
    const start = performance.now()
    let last = start,
      rounds = 0,
      visits = 0
    let frames = [],
      selection = [],
      input = []
    for (;;) {
      for (const i of [1, 2, 3, 4, 5, 6, 0]) {
        stage = 'tab-' + i
        const sample = await visit(page, tabs, i)
        frames.push(...sample.deltas)
        input.push(sample.inputMs)
        selection.push(sample.selectedMs)
        visits++
      }
      rounds++
      await clean(page)
      const now = performance.now()
      if (now - last >= interval * 1000 || now - start >= duration * 1000) {
        record('checkpoint', {
          rounds,
          visits,
          frameMs: describe(frames),
          inputMs: describe(input),
          selectionMs: describe(selection),
          over33ms: frames.filter((t) => t > 33.33).length,
          memory: await memory(cdp),
          errors,
        })
        frames = []
        selection = []
        input = []
        last = now
      }
      if (now - start >= duration * 1000) break
    }
    stage = 'memory'
    const retained = await memory(cdp, true)
    record('end', {
      rounds,
      visits,
      runMs: Math.round(performance.now() - start),
      retained,
      heapDeltaMiB: round(retained.usedMiB - baseline.usedMiB),
      nodeDelta: retained.nodes - baseline.nodes,
      errors,
    })
  } finally {
    await cdp.detach()
  }
}

async function verifyRestart(page) {
  stage = 'restart'
  watch(page)
  const result = await page.evaluate(async () => {
    const s = await window.music.call('storageRead')
    return [
      !!(await window.music.call('account')),
      s.files?.length,
      s.settings?.privateMode,
      s.settings?.sounds,
    ]
  })
  assert.deepEqual(result, [false, count, true, false])
  await page.locator('.libraryTabs').getByRole('radio').nth(1).click()
  await page.getByText('Поисковый запрос остаётся на этом компьютере.', { exact: true }).waitFor()
  assert.equal(await page.getByRole('radio', { name: 'На устройстве', exact: true }).count(), 0)
  assert.deepEqual(errors, { page: 0, console: 0, network: 0, crashes: 0 })
  record('restored', { files: count, search: 'local', private: true, errors })
}

console.log('Report', join('.cache', 'soak', profile + '.jsonl'))
record('start', {
  mode: opts.web ? 'chrome-fixture' : 'WebView2',
  seconds: duration,
  checkpointSeconds: interval,
})
try {
  if (opts.web) {
    const browser = await chromium.launch({
      ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
      headless: true,
      args: ['--mute-audio', '--disable-background-networking'],
    })
    const store = {}
    try {
      await synthetic(browser, run, store)
      await synthetic(browser, verifyRestart, store)
    } finally {
      await browser.close()
    }
  } else {
    const options = { profile, exe, packaged: true }
    await launch(run, options)
    await launch(verifyRestart, options)
  }
  assert.deepEqual(errors, { page: 0, console: 0, network: 0, crashes: 0 })
  record('pass', { errors })
} catch (error) {
  record('failed', { stage, errors })
  throw error
}
