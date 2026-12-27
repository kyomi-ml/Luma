import assert from 'node:assert/strict'

// Storage epochs and the account change independently, just as in the Windows host.
function bridge(mode) {
  const saved = sessionStorage
  const account = { uid: '42', name: 'Test' }
  const old = !saved.changed
  const online = () => (mode === 'revoke' || (mode === 'login') === !!saved.changed ? account : null)
  const epoch = old ? 1 : 2
  const state = {
    volume: 0.25,
    settings: { language: mode === 'login' ? 'en' : 'ru', sounds: false, updates: false, originals: false },
    queue: [{ id: '21', title: old ? 'Outgoing title' : 'New session', artist: 'Test', seconds: 33 }],
    position: 0,
    resume: { id: '21', time: 12 },
  }
  let emit
  const test = (window.profileTest = { fail: false })
  function change() {
    saved.changed = 'yes'
    saved.transitions = String(Number(saved.transitions || 0) + 1)
    if (mode !== 'revoke') {
      emit('account', online())
      emit('account', online())
    }
  }
  function cloud(op) {
    switch (op) {
      case 'status':
        return { connected: old && mode === 'revoke', deviceId: 'here', cached: [], local: [] }
      case 'info':
        return { deviceId: 'here', devices: [{ id: 'here', name: 'Fixture' }], account }
      case 'files':
        return { files: [] }
      case 'state':
        return { revision: 1, data: { playlists: [], queue: [], position: 0, time: 0 } }
      case 'copies':
        return { backups: [] }
      case 'revoke':
        change()
        return { self: true }
      default:
        return null
    }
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
            return location.origin + '/'
          case 'profileOpen':
            saved.opens = String(Number(saved.opens || 0) + 1)
            return {
              account: online(),
              online: !!online(),
              epoch,
              name: 'Test',
              unowned: [],
              groups: {},
              shared: [],
              people: [],
            }
          case 'storageRead':
            return structuredClone(state)
          case 'storageWrite': {
            const { value, epoch: target } = args[0]
            if (test.fail) {
              if (value.volume !== undefined) test.failedVolume = value.volume
              if (value.resume?.time === 12) test.checkpoint = true
              throw Error('Simulated disk full')
            }
            if (value.volume !== undefined && saved.changed) {
              const results = JSON.parse(saved.results || '[]')
              results.push({ target, volume: value.volume, time: value.resume?.time })
              saved.results = JSON.stringify(results)
            }
            Object.assign(state, value)
            return
          }
          case 'account':
            return online()
          case 'login':
          case 'logout':
            change()
            return
          case 'overlay':
            if (saved.changed && old) test.detached = (test.detached || 0) + 1
            return
          case 'cloud':
            return cloud(args[0].request.op)
          case 'chart':
          case 'favorites':
            return []
          case 'versions':
            return { tracks: {}, albums: {}, count: 0 }
          case 'playlists':
            return { items: [] }
          case 'device':
            return { id: '', name: 'Test' }
          default:
            return null
        }
      },
    },
  }
}

export async function checkProfileSwitch(browser, origin, serve) {
  for (const mode of ['logout', 'login', 'revoke']) {
    const page = await browser.newPage({ viewport: { width: 1330, height: 875 }, serviceWorkers: 'block' })
    const errors = []
    page.on('pageerror', (e) => errors.push(e.message))
    await page.route('**/*', serve)
    await page.routeWebSocket('**/*', (socket) => socket.close())
    page.setDefaultTimeout(7500)
    await page.addInitScript(bridge, mode)
    await page.goto(origin)
    await page.locator('.currentTrack .title').getByText('Outgoing title').waitFor()
    const button = (parent, name) => parent.getByRole('button', { name, exact: true })
    await button(page.locator('aside .bottom'), mode === 'login' ? 'Settings' : 'Настройки').click()
    await button(page.locator('.prefsNav nav'), mode === 'login' ? 'Account' : 'Аккаунт').click()
    await page.evaluate(() => {
      window.profileTest.fail = true
    })
    await page.locator('footer .tools input').press('ArrowLeft')
    await page.waitForFunction(() => window.profileTest.failedVolume !== undefined)
    const volume = await page.evaluate(() => window.profileTest.failedVolume)
    if (mode === 'revoke') {
      const devices = page.locator('.personalCloud details').filter({ hasText: 'Устройства' })
      await devices.locator('summary').click()
      await button(devices, 'Отключить').click()
      await button(devices, 'Подтвердить').click()
    } else await button(page.locator('.prefBody'), mode === 'login' ? 'Sign in with a code' : 'Выйти').click()
    const retry = button(page, mode === 'login' ? 'Retry saving' : 'Повторить сохранение')
    await retry.waitFor()
    assert.equal(await page.locator('main,footer,dialog').count(), 0)
    assert.doesNotMatch(await page.locator('body').innerText(), /Outgoing title/)
    assert.equal(await page.evaluate(() => window.profileTest.detached), 1)
    assert.equal(await page.evaluate(() => window.profileTest.checkpoint), true)
    assert.equal(await page.evaluate(() => sessionStorage.opens), '1')
    await page.evaluate(() => {
      window.profileTest.fail = false
    })
    await retry.click()
    await page.locator('.currentTrack .title').getByText('New session').waitFor()
    assert.deepEqual(await page.evaluate(() => JSON.parse(sessionStorage.results)), [
      { target: 1, volume, time: 12 },
    ])
    assert.deepEqual(await page.evaluate(() => [sessionStorage.opens, sessionStorage.transitions]), [
      '2',
      '1',
    ])
    assert.deepEqual(errors, [])
    console.log('PASS', mode, 'hidden outgoing profile, save retry to original epoch, one reload')
    await page.close()
  }
}
