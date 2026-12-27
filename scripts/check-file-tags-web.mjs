import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'

function bridge() {
  const language = location.search.includes('en') ? 'en' : 'ru'
  const files = Array.from({ length: 36 }, (_, i) => ({
    id: 'local-' + i,
    file: 'key-' + i,
    title: 'Track ' + i,
    artist: 'Artist ' + i,
    album: 'Old',
    albumArtist: 'Band',
    discNumber: 1 + (i % 2),
    trackNumber: i + 1,
    seconds: 20,
  }))
  const state = (window.fixture = {
    files,
    settings: { language, sounds: false, updates: false, originals: false, motion: false, solid: true },
    homeLayout: { start: 'files' },
    fileTags: JSON.parse(sessionStorage.getItem('saved') || '{}'),
  })
  window.fileWrites = 0
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen() {} },
    core: {
      async invoke(method, { name, args }) {
        if (name === 'init') return location.origin + '/'
        if (name === 'profileOpen')
          return { epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [] }
        if (name === 'storageRead') return structuredClone(state)
        if (name === 'storageWrite') {
          const patch = args[0].value
          if (patch.files) window.fileWrites++
          if (patch.fileTags) {
            if (window.failTags) throw Error('Disk full')
            sessionStorage.setItem('saved', JSON.stringify(patch.fileTags))
          }
          Object.assign(state, structuredClone(patch))
          return
        }
        if (name === 'versions') return { count: 0, albums: {}, tracks: {} }
        if (name === 'chart') return []
        if (name === 'device') return { id: '', name: 'Test' }
        if (name === 'cloud') return { connected: false, local: [], cached: [] }
        return null
      },
    },
  }
}
const browser = await chromium.launch({
  ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
  headless: true,
  args: ['--mute-audio', '--disable-background-networking'],
})
try {
  for (const en of [false, true]) {
    const p = await browser.newPage({
      viewport: { width: en ? 390 : 1330, height: 840 },
      reducedMotion: 'reduce',
      serviceWorkers: 'block',
    })
    p.setDefaultTimeout(7500)
    const errors = []
    p.on('pageerror', (e) => {
      errors.push(e.message)
      console.error(e.message)
    })
    await p.route('**/*', serve)
    await p.routeWebSocket('**/*', (s) => s.close())
    await p.addInitScript(bridge)
    await p.goto(origin + '/?' + (en ? 'en' : 'ru'))
    const dialog = p.locator('dialog[open]')
    const btn = (name) => dialog.getByRole('button', { name, exact: true })
    const open = () =>
      p
        .getByRole('button', { name: en ? 'Library check' : 'Проверка медиатеки', exact: true })
        .first()
        .click()
    const check = async (stage) => {
      const overflow = await dialog.evaluate((el) =>
        [el, ...el.querySelectorAll('.fileHealth,.healthRows,.healthRow,.healthBar,.batchTags,.tagChanges')]
          .filter((n) => n.scrollWidth > n.clientWidth + 3)
          .map((n) => n.className),
      )
      if (process.env.TAG_SHOTS)
        await p.screenshot({ path: process.env.TAG_SHOTS + '/' + stage + '-' + (en ? 'en' : 'ru') + '.png' })
      assert.deepEqual(overflow, [], stage)
      if (en) assert.doesNotMatch(await dialog.innerText(), /[а-яё]/i)
    }
    await open()
    const select = async () => {
      await btn(en ? 'Edit multiple' : 'Изменить несколько').click()
      for (const i of [0, 1, 2, 3])
        await dialog.getByRole('checkbox', { name: 'Track ' + i, exact: true }).click()
      await check('select')
      await btn(en ? 'Edit tags · 4' : 'Изменить теги · 4').click()
      await dialog.getByLabel(en ? 'Album' : 'Альбом', { exact: true }).fill('Orbit')
      await dialog
        .getByLabel(en ? 'Start track numbering at' : 'Начать нумерацию с', { exact: true })
        .fill('1')
      await check('edit')
      // A stale canvas from the longer edit label can stretch the dialog
      // for one frame. Inspect the first DOM commit as well as the settled layout.
      await dialog.evaluate((el) => {
        window.firstPreviewOverflow = null
        const observer = new MutationObserver(() => {
          if (!el.querySelector('.tagChanges')) return
          observer.disconnect()
          window.firstPreviewOverflow = [el, ...el.querySelectorAll('.batchTags,.healthBar')]
            .filter((node) => node.scrollWidth > node.clientWidth + 3)
            .map((node) => node.className)
        })
        observer.observe(el, { childList: true, subtree: true })
      })
      await btn(en ? 'Preview changes' : 'Проверить изменения').click()
      await dialog.locator('.tagChanges').waitFor()
      assert.deepEqual(await p.evaluate(() => window.firstPreviewOverflow), [], 'first preview frame')
      await check('preview')
    }
    await select()
    assert.deepEqual(await p.evaluate(() => window.fixture.fileTags), {})
    await btn(en ? 'Cancel' : 'Отмена').click()
    await btn(en ? 'Cancel selection' : 'Отменить выбор').click()
    assert.deepEqual(await p.evaluate(() => window.fixture.fileTags), {})
    await select()
    await p.evaluate(() => {
      window.failTags = true
    })
    await btn(en ? 'Apply' : 'Применить').click()
    await dialog.getByText('Disk full').waitFor()
    assert.deepEqual(await p.evaluate(() => window.fixture.fileTags), {})
    await p.evaluate(() => {
      window.failTags = false
    })
    await btn(en ? 'Apply' : 'Применить').click()
    await dialog.getByText(/Orbit/).first().waitFor()
    assert.equal(await p.evaluate(() => window.fileWrites), 0)
    const result = await p.evaluate(() => window.fixture.fileTags)
    assert.equal(result['key-3'].patch.trackNumber, 2)
    assert.equal(result['key-3'].patch.album, 'Orbit')
    await btn(en ? 'Undo edits' : 'Отменить правки').click()
    await p.waitForFunction(() => !Object.keys(window.fixture.fileTags).length)
    await select()
    await btn(en ? 'Apply' : 'Применить').click()
    await dialog.getByText(/Orbit/).first().waitFor()
    await p.reload()
    await open()
    await dialog.getByText(/Orbit/).first().waitFor()
    await btn(en ? 'Edit multiple' : 'Изменить несколько').click()
    await btn(en ? 'Select page' : 'Выбрать страницу').click()
    await btn(en ? 'Edit tags · 32' : 'Изменить теги · 32').click()
    await btn(en ? 'Restore shared tags' : 'Вернуть общие теги').click()
    await dialog.locator('.tagChanges').waitFor()
    assert.equal(await dialog.locator('.tagChanges > div').count(), 4)
    await btn(en ? 'Apply' : 'Применить').click()
    await p.waitForFunction(() => !Object.keys(window.fixture.fileTags).length)
    await btn(en ? 'Undo edits' : 'Отменить правки').click()
    await dialog.getByText(/Orbit/).first().waitFor()
    await p.keyboard.press('Escape')
    const search = p.locator('.search input')
    await search.fill('Orbit')
    await search.press('Enter')
    await p.locator('main .track').first().waitFor()
    assert.equal(await p.locator('main .track').count(), 4)
    assert.equal(await p.evaluate(() => window.fileWrites), 0)
    assert.deepEqual(errors, [])
    console.log(
      'PASS profile-only tag edits, preview, cancel, storage retry, undo, restart and search',
      en ? 'en 390' : 'ru 1330',
    )
    await p.close()
  }
} finally {
  await browser.close()
}
