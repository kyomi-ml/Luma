import assert from 'node:assert/strict'
import { once } from 'node:events'
import { createServer } from 'node:http'
import { chromium } from 'playwright-core'
import { testCloud } from '../cloud/test-helpers.mjs'

// Bind first so the OAuth callback and the page have the actual loopback origin.
// Chromium creates the POST headers itself. No Yandex session or network is needed.
let app, browser
const site = createServer((req, res) => app.server.emit('request', req, res))
site.listen(0, '127.0.0.1')
await once(site, 'listening')
try {
  const origin = 'http://127.0.0.1:' + site.address().port
  app = await testCloud({ origin })
  const start = await app.api('/auth/start', 'POST', { name: 'Проверка формы' })
  const { cookie, ticket } = await app.handshake('123', undefined, start)
  browser = await chromium.launch({ channel: process.env.PLAYWRIGHT_BROWSERS_PATH ? undefined : 'chrome', headless: true })
  const page = await browser.newPage()
  const [name, value] = cookie.split('=')
  await page.context().addCookies([{ name, value, url: origin + '/api/v1/auth/', httpOnly: true }])
  const url = origin + '/api/v1/auth/confirm'
  const form = await page.goto(url)
  assert.equal(form.status(), 200)
  await page.getByLabel('Код с экрана плеера').fill(start.userCode)
  const result = page.waitForResponse((res) => res.url() === url && res.request().method() === 'POST')
  await page.getByRole('button', { name: 'Подтвердить устройство' }).click()
  const response = await result
  const from = await response.request().headerValue('origin')
  const status = await app.api('/auth/poll', 'POST', { ticket })
  console.log('Confirmation', response.status(), 'origin matches:', from === origin, 'poll:', status.state)
  assert.equal(response.status(), 200)
  assert.equal(from, origin)
  assert.equal(status.state, 'invite')
  assert.equal(await page.locator('h1').innerText(), 'Компьютер подтверждён')
  const invite = app.store.invite({ bound: '123' }).code
  const session = await app.api('/auth/poll', 'POST', { ticket, invite })
  assert.equal(session.state, 'ready')
  assert.equal((await app.api('/me', 'GET', undefined, session.token)).account.id, '123')
  console.log('PASS browser form → invite → signed-in device')
} finally {
  await browser?.close()
  site.close()
  site.closeAllConnections()
  await app?.close()
}
