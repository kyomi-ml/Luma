// Produce only the synthetic cover art required by the Rust screenshot harness.
import { chromium } from 'playwright-core'
import { mkdirSync, writeFileSync } from 'node:fs'
import { resolve, join } from 'node:path'
import { sleeves } from './art.mjs'

const dir = resolve('.cache/native-covers')
mkdirSync(dir, { recursive: true })
const browser = await chromium.launch({
  channel: process.env.PLAYWRIGHT_BROWSERS_PATH ? undefined : 'chrome',
  headless: true,
})
try {
  const page = await browser.newPage()
  const images = await page.evaluate(sleeves)
  images.forEach((v, i) => writeFileSync(join(dir, 'art' + i + '.png'), Buffer.from(v.split(',')[1], 'base64')))
  console.log('Prepared', images.length, 'demo covers')
} finally {
  await browser.close()
}
