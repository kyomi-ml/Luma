// Simulated Tauri only. Never invoke the native shell, registry, installer or online services.
import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'

function bridge(language) {
  const account = { uid: '101', name: 'Test' }
  const queue = [
    { id: '11', title: 'Paper', artist: 'Test', seconds: 33 },
    { id: '12', title: 'Thread', artist: 'Test', seconds: 33 },
  ]
  const state = {
    settings: {
      language,
      updates: false,
      originals: false,
      sounds: false,
      motion: false,
      privateMode: false,
      volume: 0,
    },
    queue,
    position: 0,
    repeat: 2,
    volume: 0,
  }
  const actions = (window.actions = [])
  window.tray = []
  window.mediaUpdates = []
  window.startup = { enabled: false, hidden: false, supported: true, tray: true, conflict: false }
  window.unavailable = location.search.includes('recovery')
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: {
      listen(name, fn) {
        if (name === 'music') window.emit = (event, data) => fn({ payload: { event, data } })
      },
    },
    core: {
      async invoke(method, { name, args = [] } = {}) {
        switch (name) {
          case 'init':
            return location.origin + '/'
          case 'profileOpen':
            if (window.unavailable) throw Error('Synthetic profile issue')
            return { epoch: 47, name: 'Test', unowned: [], groups: {}, shared: [], people: [], account }
          case 'serviceRetry':
            window.unavailable = false
            setTimeout(() => window.emit('service-ready', { base: location.origin + '/' }), 30)
            return true
          case 'account':
            return account
          case 'storageMount':
            actions.push([name])
            return
          case 'storageRead':
            actions.push([name])
            return structuredClone(state)
          case 'storageWrite':
            if (window.denySave) throw Error('Synthetic storage failure')
            Object.assign(state, structuredClone(args[0].value))
            return
          case 'versions':
            return { albums: {}, tracks: {}, count: 0 }
          case 'chart':
          case 'favorites':
            return []
          case 'playlists':
            return { items: [] }
          case 'cloud':
            return { connected: false, cached: [], local: [] }
          case 'device':
            return { id: '', name: 'Offline fixture' }
          case 'stream':
            return { url: location.origin + '/fixture.wav', tag: 'Wave' }
          case 'like':
            actions.push([name, ...args])
            if (window.holdLike)
              await new Promise((resolve) => {
                window.finishLike = resolve
              })
            return true
          case 'trayUpdate':
            window.tray.push(structuredClone(args[0]))
            return
          case 'mediaSync':
            window.mediaUpdates.push(structuredClone(args[0]))
            return { smtc: true, active: false }
          case 'startupStatus':
            return structuredClone(window.startup)
          case 'startupSet':
            actions.push([name, ...args])
            if (window.deny) throw Error('Fixture denied')
            window.startup[args[0].key] = args[0].value
            return structuredClone(window.startup)
          case 'updateStatus':
            actions.push([name, ...args])
            if (!location.search.includes('recovery')) return { supported: true, phase: 'idle' }
            return {
              supported: true,
              version: '99.0.0',
              phase: args[0] === 'profileReady' ? 'updated' : 'confirming',
              profileVerified: args[0] === 'profileReady',
            }
          case 'open':
            actions.push([name, ...args])
            return true
          default:
            return null
        }
      },
    },
  }
}

async function check(browser, lang) {
  const en = lang === 'en'
  const page = await browser.newPage({
    viewport: { width: 990, height: 660 },
    serviceWorkers: 'block',
    reducedMotion: 'reduce',
  })
  page.setDefaultTimeout(7500)
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.addInitScript(bridge, lang)
  const errors = []
  page.on('pageerror', (e) => {
    errors.push(e.message)
    console.error(e.message)
  })
  const status = () => page.evaluate(() => window.tray.at(-1))
  const actions = (type) => page.evaluate((type) => window.actions.filter(([key]) => type === key), type)
  const button = (name, root = page) => root.getByRole('button', { name, exact: true })
  const side = (name) => button(name, page.locator('aside'))
  const toggle = (name) => page.getByRole('switch', { name, exact: true })
  const first = toggle(en ? 'Open at Windows sign-in' : 'Открывать при входе в Windows')
  const hidden = toggle(en ? 'Start in the system tray' : 'Запускать в трее')
  const look = () => side(en ? 'Interface' : 'Интерфейс').click()
  const account = () => side(en ? 'Account' : 'Аккаунт').click()
  const settings = () => side(en ? 'Settings' : 'Настройки').click()
  try {
    await page.goto(origin)
    await page.waitForFunction(() => window.tray.at(-1)?.ticket)
    const start = await status()
    assert.equal(start.epoch, 47)
    assert.equal(start.en, en)
    assert.equal(start.silver, 'graphite')
    assert.equal(start.state, 'paused')
    assert.equal(start.hasQueue, true)
    assert.equal(start.hasNext, true)
    const restored = await page.evaluate(() => window.mediaUpdates.at(-1))
    assert.equal(restored.duration, 33)
    assert.equal(restored.canSeek, false)
    assert.equal(restored.canNext, start.hasNext)
    assert.match(start.title, /Paper/)
    assert.equal(start.favorite, false)
    await page.evaluate(() => window.emit('control', 'next'))
    await page.waitForFunction(
      () => window.tray.at(-1)?.state === 'playing' && window.tray.at(-1)?.title.includes('Thread'),
    )
    const next = await status()
    assert.notEqual(start.ticket, next.ticket)
    const last = await page.evaluate(() => window.mediaUpdates.at(-1))
    assert.equal(last.canSeek, true)
    assert.equal(last.canNext, false)
    assert.equal(next.hasNext, last.canNext)
    await page.evaluate((key) => window.emit('tray-like', key), start.ticket)
    assert.deepEqual(await actions('like'), [])
    await page.evaluate((key) => {
      window.holdLike = true
      window.emit('tray-like', key)
      window.emit('tray-like', key)
    }, next.ticket)
    await page.waitForFunction(() => window.tray.at(-1)?.favorite === true)
    assert.deepEqual(await actions('like'), [['like', '12', true]])
    await page.evaluate(async () => {
      window.emit('tray-like', window.tray.at(-1).ticket)
      window.holdLike = false
      window.finishLike()
      await new Promise(requestAnimationFrame)
      await new Promise(requestAnimationFrame)
    })
    assert.deepEqual(await actions('like'), [['like', '12', true]])
    await page.waitForFunction(() => window.tray.at(-1).ticket)
    await page.evaluate(() => window.emit('tray-like', window.tray.at(-1).ticket))
    assert.deepEqual(await actions('like'), [
      ['like', '12', true],
      ['like', '12', false],
    ])
    await page.evaluate(() => window.emit('control', 'toggle'))
    await page.waitForFunction(() => window.tray.at(-1).state === 'paused')
    assert.equal(await page.evaluate(() => window.mediaUpdates.at(-1).canSeek), true)
    await settings()
    await look()
    await page.waitForFunction(() => window.tray.at(-1).ticket)
    const paused = await status()
    const checkPalette = async (silver) => {
      await page.waitForFunction((value) => window.tray.at(-1).silver === value, silver)
      const current = await status()
      assert.equal(current.state, 'paused')
      assert.equal(current.ticket, paused.ticket)
      assert.equal(current.title, paused.title)
    }
    const panel = page.locator('.prefBody')
    await panel.getByLabel(en ? 'Palette' : 'Палитра').selectOption('silver')
    await checkPalette('silver')
    await button(en ? 'Set up Home and glass' : 'Настроить главную и стекло', panel).click()
    await page.getByRole('radio', { name: en ? 'Black' : 'Чёрный', exact: true }).click()
    await checkPalette('black')
    await page.keyboard.press('Escape')
    await checkPalette('silver')
    console.log('PASS', lang, 'tray follows palette preview and cancel while paused without changing Like ticket')
    await account()
    await toggle(en ? 'Private listening' : 'Приватное прослушивание').check()
    await page.waitForFunction(() => window.tray.at(-1).hidden)
    const latest = await status()
    assert.equal(latest.silver, 'silver')
    assert.equal(latest.title, '')
    assert.equal(latest.ticket, '')
    assert.equal(latest.favorite, false)
    await page.evaluate((key) => window.emit('tray-like', key), next.ticket)
    assert.equal((await actions('like')).length, 2)
    assert(await page.evaluate(() => window.tray.every((t, i, all) => !i || t.revision > all[i - 1].revision)))
    console.log('PASS', lang, 'tray play/pause, active track, stale and duplicate Like, private redaction')
    await look()
    await first.waitFor()
    assert.deepEqual(await actions('startupSet'), [])
    assert.equal(await first.isChecked(), false)
    assert.equal(await hidden.isChecked(), false)
    await page.evaluate(() => (window.deny = true))
    await first.click()
    await page
      .getByText(en ? /Could not update startup settings/ : /Не удалось изменить параметры запуска/)
      .waitFor()
    assert.equal(await first.isChecked(), false)
    await page.evaluate(() => (window.deny = false))
    await first.check()
    await hidden.check()
    await first.uncheck()
    assert.equal(await hidden.isChecked(), true)
    await hidden.uncheck()
    assert.deepEqual(
      (await actions('startupSet')).map((v) => v[1]),
      [
        { key: 'enabled', value: true },
        { key: 'enabled', value: true },
        { key: 'hidden', value: true },
        { key: 'enabled', value: false },
        { key: 'hidden', value: false },
      ],
    )
    await account()
    await page.evaluate(() => Object.assign(window.startup, { tray: false, conflict: true }))
    await look()
    await first.waitFor()
    assert(await first.isDisabled())
    assert(await hidden.isDisabled())
    assert.equal((await actions('startupSet')).length, 5)
    assert.equal(await page.locator('.prefBody').evaluate((el) => el.scrollWidth <= el.clientWidth + 2), true)
    console.log('PASS', lang, 'independent startup choices, denied writes, absent tray, existing command')
    if (!en) {
      await page.goto(origin + '/?recovery')
      await button('Открыть выпуск на GitHub').click()
      assert.deepEqual(await actions('open'), [['open', 'releases', '99.0.0']])
      assert.deepEqual(await actions('updateStatus'), [['updateStatus', 'recovery']])
      await button('Повторить').click()
      await page.waitForFunction(() =>
        window.actions.some(([k, v]) => k === 'updateStatus' && v === 'profileReady'),
      )
      const order = await page.evaluate(() => window.actions.map(([k, v]) => v || k))
      assert(order.indexOf('storageMount') >= 0 && order.indexOf('storageMount') < order.indexOf('storageRead'))
      assert(order.indexOf('storageRead') < order.indexOf('profileReady'))
      await settings()
      await side('Хранилище').click()
      await page.getByText('Профиль и медиатека открылись успешно.').waitFor()
      console.log('PASS update confirmation only after profile and storage recovery')
      await page.goto(origin)
      await page.waitForFunction(() => window.tray.at(-1)?.ticket)
      const previous = await status()
      await page.evaluate(() => {
        window.denySave = true
        window.emit('account', { uid: '202' })
      })
      await page.getByText('Не удалось сохранить изменения профиля').waitFor()
      const detached = await status()
      assert.equal(detached.silver, previous.silver)
      assert.equal(detached.ticket, '')
      assert.equal(detached.title, '')
      assert.equal(detached.hasQueue, false)
      assert.equal(detached.hidden, true)
      await page.evaluate((key) => window.emit('tray-like', key), previous.ticket)
      assert.deepEqual(await actions('like'), [])
      console.log('PASS detached profile resets tray metadata and actions even when the checkpoint fails')
    }
    assert.deepEqual(errors, [])
  } catch (error) {
    console.error((await page.locator('body').innerText()).slice(-900))
    throw error
  } finally {
    await page.close()
  }
}
const browser = await chromium.launch({
  ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
  headless: true,
  args: ['--disable-background-networking', '--mute-audio'],
})
try {
  for (const lang of ['ru', 'en']) await check(browser, lang)
} finally {
  await browser.close()
}
