// Run after the Vite build. All requests, accounts and installer actions are synthetic.
import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'
import { assertEnglishCloudCopy } from './check-cloud-copy.mjs'
import { tr, selectLanguage } from '../src/uiText.mjs'

function bridge() {
  const [language, mode, receipt] = location.search.slice(1).split('-')
  const account = mode === 'cloud' ? { uid: '42', name: 'Test' } : null
  const settings = { language, updates: true, repo: '', sounds: false, originals: false }
  const profile = {
    account,
    online: !!account,
    epoch: 1,
    name: 'Test',
    unowned: [],
    groups: {},
    shared: [],
    people: [],
  }
  const state = { settings }
  const native = !!receipt || ['manual', 'fail', 'retry', 'leave'].includes(mode) || mode.startsWith('auto')
  const restarted = mode === 'retry' && sessionStorage.getItem('mock-updated') === 'done'
  if (mode.startsWith('auto')) Object.assign(settings, { repo: mode === 'auto' ? 'kyomi-ml/noctlume' : 'kyomi-ml/Luma', autoInstall: true })
  let emit
  const test = (window.test = {
    online: mode !== 'broken',
    state,
    checks: 0,
    links: [],
    retries: 0,
    timers: 0,
    polls: 0,
    statusReads: [],
    profileFailures: mode === 'retry' && !restarted ? 3 : 0,
    pollFailures: 0,
    detach: () => emit('account', { uid: '202' }),
    exit: () => emit('request-close'),
    actions: [],
    status: { supported: true, phase: 'idle' },
  })
  if (receipt) {
    test.status = receipt === 'relaunch'
      ? { supported: true, phase: 'updated', version: '50.0.1', profileVerified: true, restartFailed: true }
      : { supported: receipt !== 'installer', phase: 'error', version: '50.0.1', error: receipt }
  }
  window.addEventListener('checkpoint', () => test.actions.push('checkpoint'))
  const interval = window.setInterval.bind(window)
  window.setInterval = (fn, delay, ...args) => {
    if (delay === 86400000) test.timers++
    return interval(fn, delay, ...args)
  }
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: {
      listen(_, cb) {
        emit = (event, data) => cb({ payload: { event, data } })
      },
    },
    core: {
      async invoke(method, { name, args }) {
        switch (name) {
          case 'init':
          case 'profileOpen':
            if (!test.online)
              throw Error('Фоновая служба недоступна. Повторите действие после восстановления.')
            if (name === 'init') return location.origin + '/'
            if (mode === 'first' && !args.length) return { needSnapshot: true }
            return profile
          case 'serviceRetry':
            test.retries++
            setTimeout(() => {
              test.online = true
              emit('service-ready', { base: location.origin + '/' })
            }, 100)
            return true
          case 'showProfileFolder':
            test.folderArgs = args
            throw Error('Не удалось открыть папку профиля.')
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite':
            if (test.failSave) throw Error('disk full')
            Object.assign(state, args[0].value)
            return
          case 'account':
            return account
          case 'chart':
          case 'favorites':
            return []
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'playlists':
            return { items: [] }
          case 'device':
            return { id: '', name: 'Test' }
          case 'backupList':
            return [{ id: 'damaged', damaged: true, bytes: 42 }]
          case 'checkVersion':
            test.checks++
            if (native) return { update: true, latest: '50.0.1', sha256: 'a'.repeat(64), size: 2 ** 25 }
            if (test.checks === 1) throw Error('Установщик MSI ещё недоступен. Повторите проверку позже.')
            return new Promise((resolve) => {
              test.finish = () =>
                resolve({ update: true, latest: '50.0.1', sha256: 'a'.repeat(64), size: 2 ** 25 })
            })
          case 'updateStatus':
            test.statusReads.push(args[0] || 'poll')
            if (args[0] === 'profileReady' && test.profileFailures > 0) {
              test.profileFailures--
              throw Error('Synthetic busy')
            }
            if (!args.length && test.pollFailures > 0) {
              test.pollFailures--
              // Keep the first rejection under the test's control. Start the
              // cancellation in the first task after the retry has been armed.
              if (mode === 'leave' && test.holdPoll) {
                test.holdPoll = false
                await new Promise(resolve => {
                  test.failPoll = () => {
                    test.failPoll = null
                    resolve()
                  }
                })
              }
              throw Error('Synthetic transient')
            }
            if (restarted && args[0] === 'profileReady') {
              await new Promise(resolve => { test.finishVerification = resolve })
              return { supported: true, phase: 'updated', version: '50.0.1', profileVerified: true }
            }
            return native ? structuredClone(test.status) : null
          case 'updateDownload':
            test.actions.push([name, ...args])
            test.status = { supported: true, phase: 'downloading', version: args[0], received: 5, total: 20 }
            return structuredClone(test.status)
          case 'updateCancel':
            test.actions.push(name)
            test.status = { supported: true, phase: 'cancelled' }
            return structuredClone(test.status)
          case 'updateInstall':
            test.actions.push([name, ...args])
            if (mode === 'retry') {
              await new Promise(resolve => { test.finishInstall = resolve })
              sessionStorage.setItem('mock-updated', 'done')
            }
            return { supported: true, phase: 'installing' }
          case 'exitAfterSave':
          case 'showSaveError':
            test.actions.push(name)
            return
          case 'open':
            if (test.blocked) throw Error('Не удалось открыть браузер')
            test.links.push(args)
            return
          case 'cloud': {
            if (args[0].request.op === 'start') return { userCode: '000000' }
            if (args[0].request.op === 'poll') {
              test.polls++
              if (args[0].request.confirm) throw Error('Проверьте приглашение.')
              return { state: 'invite', name: 'Test' }
            }
            return { connected: false, cached: [], local: [] }
          }
          default:
            return null
        }
      },
    },
  }
}

const browser = await chromium.launch({
  ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
  headless: true,
  args: ['--disable-background-networking', '--mute-audio'],
})
try {
  const page = await browser.newPage({ viewport: { width: 870, height: 600 }, serviceWorkers: 'block' })
  const errors = []
  page.setDefaultTimeout(9000)
  page.on('pageerror', (e) => errors.push(e.message))
  await page.route('**/*', serve)
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await page.addInitScript(bridge)
  const button = (label, scope = page) => scope.getByRole('button', { name: tr(label), exact: true })
  const nav = page.locator('.prefsNav nav')
  const body = page.locator('.prefBody')
  const cloud = page.locator('.personalCloud')
  const settings = () => button('Настройки', page.locator('aside .bottom'))
  const toStorage = async () => {
    await settings().click()
    await button('Хранилище', nav).click()
  }
  const statusReads = () => page.evaluate(() => window.test.statusReads)
  await page.goto(origin + '/?ru-retry')
  await toStorage()
  const retry = button('Повторить', body)
  await retry.waitFor()
  await page.waitForTimeout(600)
  assert.deepEqual(await statusReads(), ['profileReady', 'profileReady', 'profileReady'])
  await retry.click()
  await button('Проверить обновления').click()
  await page.evaluate(() => { window.test.pollFailures = 4 })
  await button('Скачать обновление').click()
  await page.evaluate(() => { window.test.status.phase = 'ready' })
  await retry.waitFor()
  assert.equal(await body.getByRole('progressbar', { name: 'Загрузка MSI' }).count(), 0)
  assert.deepEqual(await statusReads(), [...Array(4).fill('profileReady'), ...Array(3).fill('poll')])
  await retry.click()
  const restart = button('Установить и перезапустить')
  await restart.waitFor()
  assert.deepEqual(await statusReads(), [...Array(4).fill('profileReady'), ...Array(5).fill('poll')])
  await restart.evaluate(el => {
    el.click()
    el.click()
    window.test.exit()
  })
  await page.waitForFunction(() => !!window.test.finishInstall)
  await page.evaluate(() => window.test.finishInstall())
  await page.waitForFunction(() => window.test.actions.includes('exitAfterSave'))
  assert.deepEqual(await page.evaluate(() => window.test.actions), [
    ['updateDownload', '50.0.1'], 'checkpoint', ['updateInstall', '50.0.1', true], 'exitAfterSave',
  ])
  await page.reload()
  await page.waitForFunction(() => !!window.test.finishVerification)
  await settings().focus()
  await page.evaluate(() => window.test.finishVerification())
  await page.locator('.toast').filter({ hasText: 'Установлена версия 50.0.1' }).waitFor()
  assert.ok(await settings().evaluate(el => document.activeElement === el), 'Confirmation must preserve keyboard focus')
  await toStorage()
  await body.getByText('Профиль и медиатека открылись успешно.', { exact: true }).waitFor()
  assert.deepEqual(await statusReads(), ['profileReady'])
  console.log('PASS bounded status retries, single simulated MSI install, restart verification and focus')

  await page.goto(origin + '/?ru-leave')
  await toStorage()
  await button('Проверить обновления').click()
  await page.evaluate(() => { window.test.pollFailures = 6 })
  async function interruptRetry(detach) {
    await page.evaluate(() => { window.test.holdPoll = true })
    await button('Скачать обновление').click()
    const cancel = button('Отменить загрузку')
    await cancel.waitFor()
    await page.waitForFunction(() => !!window.test.failPoll)
    // A round trip to the driver can exceed the 500 ms retry on a busy VM.
    // Reject and interrupt within the page, keeping the real retry deadlines.
    await cancel.evaluate((el, detach) => {
      window.test.failPoll()
      setTimeout(() => {
        if (detach) {
          window.test.failSave = true
          window.test.detach()
        } else el.click()
      }, 0)
    }, detach)
  }
  await interruptRetry(false)
  await body.getByText('Загрузка отменена').waitFor()
  await page.waitForTimeout(850)
  assert.deepEqual(await statusReads(), ['profileReady', 'poll'])
  await interruptRetry(true)
  await page.getByText('Не удалось сохранить изменения профиля').waitFor()
  await page.waitForTimeout(850)
  assert.deepEqual(await statusReads(), ['profileReady', 'poll', 'poll'])
  console.log('PASS cancellation and detached profile stop pending update status retries')

  const repair = 'Закройте плеер, откройте MSI установленной версии и выберите «Восстановить».'
  await page.goto(origin + '/?ru-broken-installer')
  await page.getByText(repair, { exact: true }).waitFor()
  assert.deepEqual(await statusReads(), ['recovery'])
  assert.deepEqual(await page.evaluate(() => window.test.links), [])
  for (const language of ['en', 'ru']) {
    selectLanguage(language)
    for (const [receipt, summary] of Object.entries({
      previous: 'Обновление не завершилось. Прежняя версия осталась на компьютере.',
      cancelledPrevious: 'Установка отменена. Прежняя версия осталась на компьютере.',
      installer: 'Не удалось проверить, какая версия осталась после установки.',
      installCancelled: 'Установка отменена. Прежнюю версию не удалось проверить.',
      reboot: 'Чтобы завершить обновление, перезагрузите компьютер.',
      restart: 'Перезапуск после обновления не подтверждён. Если Windows запросила перезагрузку, перезагрузите компьютер.',
      relaunch: 'После установки плеер не смог запуститься автоматически.',
      network: 'Не удалось скачать обновление. Проверьте соединение и повторите попытку.',
    })) {
      await page.goto(origin + '/?' + language + '-receipt-' + receipt)
      await toStorage()
      await body.getByText(tr(summary), { exact: true }).waitFor()
      const needsRepair = receipt === 'installer' || receipt === 'installCancelled'
      assert.equal(await body.getByText(tr(repair), { exact: true }).count(), Number(needsRepair))
      assert.equal(await body.getByText(tr('Чтобы завершить обновление, перезагрузите компьютер.'), {
        exact: true,
      }).count(), Number(receipt === 'reboot'))
      assert.equal(await button('Установить и перезапустить').count(), 0)
      assert.equal(await body.getByRole('switch', {
        name: tr('Загружать автоматически и устанавливать при выходе'),
      }).count(), Number(receipt !== 'installer'))
      assert.deepEqual(await page.evaluate(() => window.test.actions), [])
      assert.deepEqual(await page.evaluate(() => window.test.links), [])
      assert.ok(await body.evaluate(el => el.scrollWidth <= el.clientWidth + 1))
      if (language === 'en') assert.doesNotMatch(await body.innerText(), /[А-Яа-яЁё]/)
    }
    console.log('PASS', language, 'MSI retention, explicit cancellation, repair, reboot and player launch messages')
  }

  await page.goto(origin + '/?ru-broken')
  await page.getByText('Как сохранить медиатеку').click()
  await button('Открыть папку профиля').click()
  await page.getByText('Не удалось открыть папку профиля.', { exact: true }).waitFor()
  assert.deepEqual(await page.evaluate(() => window.test.folderArgs), [])
  assert.equal(await page.locator('.recoveryHelp code').innerText(), '%LOCALAPPDATA%\\nosociety-music\\profile\\v6')
  assert.equal(await page.locator('.recoveryHelp').evaluate((box) => box.scrollWidth <= box.clientWidth), true)
  await button('Повторить').click()
  await page.locator('.homeView').waitFor()
  assert.equal(await page.evaluate(() => window.test.retries), 1)
  assert.equal(await page.evaluate(() => window.music.call('fileUrl', 'test')), origin + '/files/test')
  for (const language of ['ru', 'en']) {
    selectLanguage(language)
    await page.goto(origin + '/?' + language + '-first')
    await button('Загрузить чарт ещё раз').waitFor()
    await button('Яндекс Музыка', page.locator('.homeStart')).click()
    await button('Войти по коду').waitFor()
    assert.equal(await page.locator('dialog[open]').count(), 0)
    await button('Хранилище', nav).click()
    const toggle = body.getByRole('switch', { name: tr('Проверять обновления при запуске и раз в сутки') })
    assert.equal(await toggle.isChecked(), false)
    assert.equal(await page.evaluate(() => window.test.timers), 0)
    await toggle.check()
    await page.waitForFunction(() => window.test.timers === 1)
    await toggle.uncheck()
    await page.waitForFunction(() => !window.test.state.settings.updates)
    const check = button('Проверить обновления')
    await check.click()
    await body.getByText(tr('Установщик MSI ещё недоступен. Повторите проверку позже.')).waitFor()
    const msi = button('Скачать MSI x64')
    assert.equal(await msi.count(), 0)
    await check.click()
    await body.getByText(tr('Проверяю обновления…')).waitFor()
    assert.ok(await check.isDisabled())
    await page.evaluate(() => window.test.finish())
    await msi.waitFor()
    assert.equal(await body.getByLabel('SHA-256').inputValue(), 'a'.repeat(64))
    assert.equal(await page.evaluate(() => window.test.checks), 2)
    assert.deepEqual(await page.evaluate(() => window.test.links), [])
    await msi.click()
    await button('Релиз на GitHub').click()
    assert.deepEqual(await page.evaluate(() => window.test.links), [
      ['msi', '50.0.1'],
      ['releases', '50.0.1'],
    ])
    await page.evaluate(() => {
      window.test.blocked = true
    })
    await msi.click()
    await body.getByText(tr('Не удалось открыть браузер')).waitFor()
    assert.ok(await body.evaluate((el) => el.scrollWidth <= el.clientWidth + 1))
    await button('Резервные копии').click()
    assert.ok(await button('Восстановить копию').isDisabled())
    await page.keyboard.press('Escape')

    await page.goto(origin + '/?' + language + '-cloud')
    await button('Настройки', page.locator('aside .bottom')).click()
    await button('Аккаунт', nav).click()
    await button('Подключить через Яндекс ID', cloud).click()
    await button('Я ввёл код', cloud).click()
    const confirm = button('Подтвердить', cloud)
    assert.ok(await confirm.isDisabled())
    assert.equal(await page.locator('.toast').count(), 0, 'No false success while confirmation is pending')
    const invite = cloud.getByLabel(tr('Приглашение'))
    await invite.fill('   ')
    assert.ok(await confirm.isDisabled())
    await invite.fill('invalid-example')
    await confirm.click()
    await cloud.getByText(tr('Проверьте приглашение.')).waitFor()
    assert.equal(await page.evaluate(() => window.test.polls), 2)
    await button('Отмена', cloud).click()
    await button('Подключить через Яндекс ID', cloud).waitFor()
    assert.equal(await cloud.getByRole('alert').count(), 0)
    if (language === 'en') assertEnglishCloudCopy(await cloud.innerText())
    console.log(
      'PASS',
      language,
      'first launch, MSI metadata and links, backup safeguards, cloud invite and cancel',
    )
  }
  for (const language of ['ru', 'en']) {
    selectLanguage(language)
    for (const mode of ['manual', 'fail', 'auto', 'autolate', 'autopending']) {
      await page.goto(origin + '/?' + language + '-' + mode)
      await button('Настройки', page.locator('aside .bottom')).click()
      await button('Хранилище', nav).click()
      const auto = body.getByRole('switch', { name: tr('Загружать автоматически и устанавливать при выходе') })
      assert.equal(await auto.isChecked(), mode.startsWith('auto'))
      if (!mode.startsWith('auto')) {
        await button('Проверить обновления').click()
        await button('Скачать обновление').click()
        await button('Отменить загрузку').click()
        await body.getByText(tr('Загрузка отменена')).waitFor()
        await button('Скачать обновление').click()
        await page.evaluate(() => Object.assign(window.test.status, { phase: 'error', error: 'integrity' }))
        await body.getByText(tr('Проверка SHA-256 не пройдена. Установка отменена.')).waitFor()
        assert.equal(await button('Установить и перезапустить').count(), 0)
        await button('Скачать обновление').click()
      }
      const progress = body.getByRole('progressbar', { name: tr('Загрузка MSI') })
      await progress.waitFor()
      assert.equal(await progress.getAttribute('value'), '25')
      if (mode === 'autolate' || mode === 'autopending') {
        // Verification can finish in the last half-second between two UI polls.
        await page.evaluate((ready) => {
          window.test.status.phase = ready ? 'ready' : 'verifying'
          window.test.exit()
        }, mode === 'autolate')
        await page.waitForFunction(() => window.test.actions.includes('exitAfterSave'))
        assert.deepEqual(await page.evaluate(() => window.test.actions.filter((x) => x[0] === 'updateInstall')),
          mode === 'autolate' ? [['updateInstall', '50.0.1', false]] : [])
        continue
      }
      await button('Интерфейс', nav).click()
      await page.evaluate(() => { window.test.status.phase = 'ready' })
      await button('Хранилище', nav).click()
      const install = button('Установить и перезапустить')
      await install.waitFor()
      assert.deepEqual(await page.evaluate(() => window.test.actions.at(-1)), ['updateDownload', '50.0.1'])
      if (language === 'en') assert.doesNotMatch(await body.innerText(), /[А-Яа-яЁё]/)
      if (mode === 'fail') {
        await page.evaluate(() => { window.test.failSave = true })
        await body.getByRole('switch', { name: tr('Проверять обновления при запуске и раз в сутки') }).check()
        await install.click()
        await page.waitForFunction(() => window.test.actions.includes('showSaveError'))
        assert.deepEqual(await page.evaluate(() => window.test.actions.slice(-2)), ['checkpoint', 'showSaveError'])
        continue
      }
      if (mode === 'auto') await page.evaluate(() => window.test.exit())
      else await install.click()
      await page.waitForFunction(() => window.test.actions.includes('exitAfterSave'))
      assert.deepEqual(await page.evaluate(() => window.test.actions.slice(-3)), [
        'checkpoint', ['updateInstall', '50.0.1', mode === 'manual'], 'exitAfterSave',
      ])
    }
    console.log('PASS', language, 'cancel, integrity failure, retry, progress across navigation, save failure, manual restart and unattended exit')
  }
  assert.deepEqual(errors, [])
  console.log('PASS service recovery during startup and no unhandled page errors')
} finally {
  await browser.close()
}
