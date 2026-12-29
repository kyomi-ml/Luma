// A public, signed-out browser follows the same README link as a Windows user.
// Deliberately keep the downloaded file in an isolated folder until verified.
import { chromium } from 'playwright-core'
import { mkdir, readFile, rename } from 'node:fs/promises'
import { createHash } from 'node:crypto'
import { resolve } from 'node:path'
import assert from 'node:assert/strict'
const home = 'https://github.com/kyomi-ml/Luma'
const version = process.argv[2] || JSON.parse(await readFile('package.json', 'utf8')).version
const expected = process.argv[3]
assert.match(version, /^\d+\.\d+\.\d+$/)
assert.match(expected, /^[a-f0-9]{64}$/i)
const dir = resolve('.cache', 'public-msi', version)
await mkdir(dir, { recursive: true })
const file = 'Luma-' + version + '-x64.msi'
const browser = await chromium.launch({ channel: process.env.PLAYWRIGHT_BROWSERS_PATH ? undefined : 'chrome', headless: true })
try {
  const page = await browser.newPage({ acceptDownloads: true, serviceWorkers: 'block' })
  const response = await page.goto(home, { waitUntil: 'domcontentloaded', timeout: 60000 })
  assert.equal(response.status(), 200)
  const link = page.locator('article a[href$="/' + file + '"]').first()
  await link.waitFor({ timeout: 20000 })
  const url = new URL(await link.getAttribute('href'), home)
  assert.equal(url.href, home + '/releases/download/v' + version + '/' + file)
  console.log('PASS GitHub home, public README, MSI release URL')
  const download = page.waitForEvent('download', { timeout: 90000 })
  await link.click()
  const asset = await download
  assert.equal(asset.suggestedFilename(), file)
  const target = resolve(dir, file)
  await asset.saveAs(target + '.part')
  const bytes = await readFile(target + '.part')
  assert.equal(createHash('sha256').update(bytes).digest('hex'), expected.toLowerCase())
  await rename(target + '.part', target)
  console.log('PASS complete browser download, SHA-256', file, bytes.length)
} catch (e) {
  console.error(
    'GitHub download check failed',
    e.name,
    String(e.message)
      .split('\n')[0]
      .replace(/https?:\S+/g, '[url]'),
  )
  process.exitCode = 1
} finally {
  await browser.close()
}
