import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'

function bridge(language) {
  const solo = location.search.includes('yandex-only')
  const account = { uid: '111', name: 'Test' }
  const deviceId = 'a'.repeat(32)
  const files = ['A', 'B', 'C', 'D'].map((title, i) => ({
    id: 'local-' + title,
    title,
    artist: 'Sample',
    seconds: 99,
    file: title,
    digest: ['a', 'b', 'a', 'd'][i].repeat(64),
  }))
  const cloudFiles = ['e', 'f'].map((s) => ({
    id: s.repeat(64),
    title: 'Remote ' + s,
    artist: 'Test',
    type: 'audio/wav',
    size: 1024,
  }))
  const pending = ['one', 'two'].map((id, i) => ({
    id,
    title: 'Personal ' + (i + 1),
    tracks: [{ id: '50', title: 'Catalog' }, { fileId: cloudFiles[i].id }, { fileId: cloudFiles[0].id }],
  }))
  const catalog = { id: '56', title: 'Catalog', artist: 'Test', albumId: '88', seconds: 120 }
  const lists = [{ id: 'mix', title: 'My Mix', tracks: [catalog, files[0], files[1], catalog], kind: 'list' }]
  window.data = {
    files,
    lists,
    homeLayout: { start: 'files' },
    settings: { language, updates: false, originals: false, motion: false, sounds: false, personalAuto: true },
    volume: 0,
  }
  const local = []
  const uploads = []
  window.seen = []
  window.picks = []
  let rejectUpload = !solo
  let interrupted
  let first = true
  const estimate = {
    token: 'opaque',
    bytes: 8192,
    catalog: 1024,
    covers: 2048,
    copyCount: 1,
    copies: 4096,
    coverCount: 1,
    temp: 1024,
    reclaim: 1024,
  }
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen() {} },
    core: {
      async invoke(method, { name, args = [] } = {}) {
        switch (name) {
          case 'profileOpen':
            return { epoch: 9, name: 'Test', unowned: [], groups: {}, shared: [], people: [], account }
          case 'init':
            return location.origin + '/'
          case 'versions':
            return { albums: {}, tracks: {}, count: 0 }
          case 'storageRead':
            return structuredClone(window.data)
          case 'storageWrite':
            Object.assign(window.data, structuredClone(args[0].value))
            return
          case 'pick':
            return new Promise((resolve) => {
              window.picks.push((file) => resolve([{ id: 'local-' + file, file, title: file, seconds: 5 }]))
            })
          case 'account':
            return account
          case 'favorites':
          case 'chart':
            return []
          case 'playlists':
            return { items: [] }
          case 'device':
            return { name: 'Test', id: '' }
          case 'offlineAvailability':
            return ['C', 'D']
          case 'libraryChoose':
            window.seen.push([name, ...args])
            return null
          case 'cacheReport':
            return estimate
          case 'clearCache':
            window.seen.push([name, ...args])
            await new Promise((resolve) => setTimeout(resolve, 70))
            return { ...estimate, bytes: 7168, freed: 1024, reclaim: 0, token: 'new' }
          case 'backupList':
            return [{ id: 'copy', createdAt: 1700000000000, lists: 2, queue: 1, files: 4, bytes: 65536 }]
          case 'backupPlaylists':
            window.seen.push([name, ...args])
            return [
              { id: 'empty', title: 'Empty', slot: 'list:000000000000', count: 0, sample: [] },
              { id: 'mix', title: 'My Mix', slot: 'list:000000000001', count: 4, sample: ['Alpha', 'Beta'] },
            ]
          case 'backupRestorePlaylist':
            window.seen.push([name, ...args])
            if (first) {
              first = false
              throw Error('test')
            }
            sessionStorage.restored = JSON.stringify(args[0])
            return { safety: 'saved' }
          case 'catalogPreview':
            window.seen.push([name, ...args])
            return { ready: [0, 3], local: [1], bytes: 1024, excluded: { owner: 1 }, stamps: { 1: 'checked' } }
          case 'upload':
            window.seen.push([name, ...args])
            return { added: args[1].length }
          case 'cloud': {
            const r = args[0].request
            const op = r.op
            window.seen.push(['cloud', r])
            if (op === 'info') return { account, deviceId, devices: [] }
            if (op === 'status')
              return { connected: !solo, deviceId, cached: solo ? [] : cloudFiles, local: [...local] }
            if (op === 'state')
              return { revision: 3, data: { queue: [], position: 0, time: 0, playlists: pending } }
            if (op === 'files') return { files: r.destination === 'yandex' ? uploads : cloudFiles }
            if (op === 'copies') return { backups: [] }
            if (op === 'owned') return ['A', 'B'].map((key) => ({ key, size: 1024 }))
            if (op === 'cancel') {
              interrupted?.()
              return
            }
            if (op === 'upload') {
              if (r.key === 'B' && rejectUpload) {
                rejectUpload = false
                throw Error('Synthetic failure')
              }
              if (r.key === 'A' && window.pauseFirst) {
                await new Promise((resolve) => {
                  interrupted = resolve
                })
                window.pauseFirst = false
                throw Error('Interrupted')
              }
              uploads.push({ id: r.digest, size: 1024, title: r.title, artist: 'Sample' })
              return { id: r.digest }
            }
            if (op === 'download') {
              local.push(r.id)
              return { id: r.id }
            }
            return null
          }
          default:
            return null
        }
      },
    },
  }
}
async function delayedImports(browser) {
  const page = await browser.newPage({ serviceWorkers: 'block', reducedMotion: 'reduce' })
  page.setDefaultTimeout(7500)
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (ws) => ws.close())
  await page.addInitScript(bridge, 'ru')
  try {
    await page.goto(origin)
    const add = page.getByRole('button', { name: 'Добавить файлы', exact: true }).first()
    await add.click()
    await page.waitForFunction(() => window.picks.length === 1)
    // The picker has closed, but the sidecar is still reading the recordings.
    await page.locator('[data-track="local-A"]').first().click({ button: 'right' })
    await page.getByRole('button', { name: 'Убрать из медиатеки', exact: true }).click()
    await page.waitForFunction(() => !window.data.files.some((t) => t.file === 'A'))
    await page.locator('aside .libraryTabs').getByLabel('Медиатека', { exact: true }).click()
    await add.click()
    await page.waitForFunction(() => window.picks.length === 2)
    await page.evaluate(() => window.picks[1]('F'))
    await page.waitForFunction(() => window.data.files.some((t) => t.file === 'F'))
    await page.evaluate(() => window.picks[0]('E'))
    await page.waitForFunction(() => window.data.files.some((t) => t.file === 'E'))
    assert.deepEqual(await page.evaluate(() => window.data.files.map((t) => t.file)), ['E', 'F', 'B', 'C', 'D'])
    console.log('PASS out-of-order imports keep intervening removals and additions')
  } finally {
    await page.close()
  }
}
async function inspect(browser, lang) {
  const en = lang === 'en'
  const page = await browser.newPage({
    serviceWorkers: 'block',
    reducedMotion: 'reduce',
    viewport: { width: 870, height: 600 },
  })
  const errors = []
  page.setDefaultTimeout(5800)
  page.on('pageerror', (error) => {
    errors.push(error.message)
    console.error(error.message)
  })
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (ws) => ws.close())
  await page.addInitScript(bridge, lang)
  const dialog = page.locator('dialog[open]')
  const cloud = page.locator('.personalCloud')
  const b = (name, root = page) => root.getByRole('button', { name, exact: true })
  const side = (name) => b(name, page.locator('aside'))
  const check = async (stage) => {
    const overflow = await page.evaluate(() =>
      [
        ...document.querySelectorAll(
          'dialog[open],.offlineHealth,.transferPreview,.transferFollow,.careActions,.personalCloud,.healthRow,.backupRow',
        ),
      ]
        .filter((el) => el.clientWidth && el.scrollWidth > el.clientWidth + 3)
        .map((el) => el.className || el.nodeName),
    )
    assert.deepEqual(overflow, [], stage)
    if (process.env.OFFLINE_SHOTS === '1')
      await page.screenshot({ path: '.cache/offline-test-' + stage + '-' + lang + '.png' })
    assert.deepEqual(errors, [], stage)
  }
  const ops = (op) =>
    page.evaluate((op) => window.seen.filter((v) => v[0] === 'cloud' && v[1].op === op).map((v) => v[1]), op)
  const calls = (method) => page.evaluate((method) => window.seen.filter((v) => v[0] === method), method)
  try {
    await page.goto(origin)
    await b(en ? 'Library check' : 'Проверка медиатеки')
      .first()
      .click()
    await b(en ? 'Check offline files' : 'Проверить офлайн', dialog).click()
    const issue = dialog.getByRole('combobox', { name: en ? 'Show files' : 'Какие файлы показать' })
    await issue.waitFor()
    assert.equal(await issue.locator('option').count(), 3)
    await issue.selectOption('pending')
    assert.equal(await dialog.locator('.healthRow').count(), 2)
    await issue.selectOption('moved')
    assert.equal(await dialog.locator('.healthRow strong').innerText(), 'C')
    await check('health')
    await b(en ? 'Choose new folder' : 'Выбрать новую папку', dialog).click()
    await dialog.waitFor({ state: 'hidden' })
    assert.equal((await calls('libraryChoose'))[0][1].mode, 'repair')
    assert.equal(await page.evaluate(() => window.data.lists[0].tracks.length), 4)
    await page.setViewportSize({ width: 1140, height: 755 })
    await b('My Mix', page.locator('nav.saved')).click()
    await b(en ? 'Save to Yandex Music' : 'Сохранить в Яндекс Музыке').click()
    await dialog.getByRole('switch').waitFor()
    assert.equal((await calls('catalogPreview'))[0][3], 9)
    assert.equal((await calls('upload')).length, 0)
    await check('catalog')
    await b(en ? 'Create playlist' : 'Создать плейлист', dialog).click()
    await dialog.waitFor({ state: 'hidden' })
    assert.deepEqual(
      (await calls('upload'))[0][2].map((t) => t.id),
      ['56', '56'],
    )
    await b(en ? 'Save to Yandex Music' : 'Сохранить в Яндекс Музыке').click()
    await dialog.getByRole('switch').check()
    await b(en ? 'Create playlist' : 'Создать плейлист', dialog).click()
    await dialog.waitFor({ state: 'hidden' })
    const target = (await calls('upload'))[1]
    assert.equal(target[2][1].stamp, 'checked')
    assert.deepEqual(
      target[2].map((t) => t.id),
      ['56', 'local-A', '56'],
    )
    console.log(
      'PASS',
      lang,
      'missing/moved/pending, folder repair, catalog preview, local consent, duplicate order',
    )
    const settings = () => side(en ? 'Settings' : 'Настройки').click()
    const storage = () => side(en ? 'Storage' : 'Хранилище').click()
    await settings()
    await storage()
    await b(en ? 'Manage' : 'Управлять').click()
    await dialog.getByRole('combobox').selectOption('512')
    const clear = b(en ? 'Free up 1 KiB' : 'Освободить 1 КиБ', dialog)
    await clear.waitFor()
    assert.equal((await calls('clearCache')).length, 0)
    await check('cache')
    await clear.evaluate((el) => {
      el.click()
      el.click()
    })
    await dialog.getByText(en ? /Still in use/ : /Осталось занято/).waitFor()
    assert.deepEqual(await calls('clearCache'), [['clearCache', 'opaque', false]])
    await b(en ? 'Done' : 'Готово', dialog).click()
    await side(en ? 'Account' : 'Аккаунт').click()
    await b(en ? 'Upload my files or resume' : 'Загрузить мои файлы или продолжить', cloud).click()
    await cloud.getByText(en ? /Ready to upload · 2/ : /К отправке · 2/).waitFor()
    assert.equal((await ops('upload')).length, 0)
    await check('queue')
    await page.evaluate(() => {
      window.pauseFirst = true
    })
    await b(en ? 'Upload files' : 'Отправить файлы', cloud).click()
    await page.waitForFunction(() => window.seen.some((v) => v[0] === 'cloud' && v[1].op === 'upload'))
    await b(en ? 'Stop' : 'Остановить', cloud).click()
    await b(en ? 'Resume' : 'Продолжить', cloud).click()
    await b(en ? 'Retry' : 'Повторить', cloud).click()
    await cloud.locator('.transferPreview').waitFor({ state: 'hidden' })
    assert.deepEqual(
      (await ops('upload')).map((t) => t.key),
      ['A', 'A', 'B', 'B'],
    )
    assert((await ops('upload')).every((t) => t.destination === 'yandex' && !t.automatic))
    const details = cloud
      .locator('details')
      .filter({ hasText: en ? 'Playlists and queue' : 'Плейлисты и очередь' })
    await details.locator('summary').press('Enter')
    const chooser = details.getByRole('combobox')
    await chooser.selectOption('one')
    await b(en ? 'Additional playlists · 0' : 'Дополнительные плейлисты · 0', cloud).click()
    await cloud.getByRole('switch', { name: 'Personal 2' }).check()
    await b(en ? 'Refresh offline copies now' : 'Обновить копии сейчас', cloud).click()
    await details.getByText(en ? /Tracks skipped/ : /Пропущено записей/).waitFor()
    const downloads = await ops('download')
    assert.deepEqual(
      downloads.map((t) => t.id),
      ['e'.repeat(64), 'f'.repeat(64)],
    )
    assert(downloads.every((t) => t.quotaMiB === 512))
    await check('selection')
    await chooser.selectOption('')
    await page.waitForFunction(
      () => window.data.settings.personalList === '' && window.data.settings.personalLists.length === 0,
    )
    console.log(
      'PASS',
      lang,
      'cache consent, quota, cancellation, single retry, selective personal offline copies',
    )
    await storage()
    await b(en ? 'Backups' : 'Резервные копии').click()
    const restore = b(en ? 'Restore one playlist' : 'Восстановить один плейлист', dialog)
    await restore.click()
    await dialog.getByText('Alpha · Beta').waitFor()
    assert.equal((await calls('backupPlaylists'))[0][1].epoch, 9)
    assert.equal(await restore.first().isDisabled(), true)
    await check('backups')
    await restore.last().click()
    assert.equal((await calls('backupRestorePlaylist')).length, 0)
    await b(en ? 'Restore' : 'Восстановить', dialog).click()
    await dialog.getByRole('alert').waitFor()
    await b(en ? 'Restore' : 'Восстановить', dialog).click()
    await page.waitForFunction(() => !!sessionStorage.restored)
    const result = await page.evaluate(() => JSON.parse(sessionStorage.restored))
    assert.deepEqual(result, { epoch: 9, id: { snapshot: 'copy', slot: 'list:000000000001', playlist: 'mix' } })
    assert.deepEqual(errors, [])
    console.log('PASS', lang, 'backup detail, empty protection, failed commit and successful profile reload')
  } catch (error) {
    console.error((await page.locator('body').innerText()).slice(-900))
    throw error
  } finally {
    await page.close()
  }
}
async function yandexOnly(browser) {
  const page = await browser.newPage({ serviceWorkers: 'block', reducedMotion: 'reduce' })
  try {
    await page.route('**/*', serve)
    await page.routeWebSocket('**/*', (ws) => ws.close())
    await page.addInitScript(bridge, 'ru')
    await page.goto(origin + '/?yandex-only')
    const side = page.locator('aside')
    await side.getByRole('button', { name: 'Настройки', exact: true }).click()
    await side.getByRole('button', { name: 'Аккаунт', exact: true }).click()
    const auto = page.getByRole('switch', { name: 'Автоматически загружать мои записи' })
    assert.equal(await auto.isChecked(), false, 'Old consent must not turn on Yandex uploads')
    await auto.check()
    await page.waitForFunction(() => window.seen.filter((v) => v[1]?.op === 'upload').length === 2, null, { timeout: 8000 })
    const calls = await page.evaluate(() => window.seen.filter(([name]) => name === 'cloud').map(([, r]) => r))
    assert.deepEqual(calls.filter((r) => r.op === 'upload').map((r) => r.key), ['A', 'B'])
    assert(calls.filter((r) => r.op === 'upload' || r.op === 'files').every((r) => r.destination === 'yandex' && r.automatic))
    assert(!calls.some((r) => ['info', 'start', 'state', 'syncQueue', 'syncPlaylists'].includes(r.op)))
    await auto.uncheck()
    await page.waitForFunction(() => window.data.settings.yandexFilesAuto === false)
    console.log('PASS Yandex-only account, separate consent, automatic owner uploads without a noctlume cloud session')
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
  await delayedImports(browser)
  await yandexOnly(browser)
  for (const language of ['ru', 'en']) await inspect(browser, language)
} finally {
  await browser.close()
}
