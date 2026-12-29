// Bake only the fixed vinyl, glass, brand and time axis from the existing
// Replay art. All titles, bars and statistics are drawn by Rust at runtime.
import { readFile, writeFile } from 'node:fs/promises'
import { chromium } from 'playwright-core'

const mark = (await readFile('src/brandMark.mjs', 'utf8')).replaceAll('export ', '')
const art = (await readFile('src/replayCanvas.mjs', 'utf8')).replace(/^import .*$/gm, '').replaceAll('export ', '')
const browser = await chromium.launch({ channel: process.env.PLAYWRIGHT_BROWSERS_PATH ? undefined : 'chrome', headless: true, args: ['--disable-background-networking'] })
try {
  const page = await browser.newPage()
  await page.addScriptTag({ content: mark + '\nconst tr = () => "";\n' + art })
  const image = await page.evaluate(() => {
    const canvas = document.createElement('canvas')
    canvas.width = posterWidth
    canvas.height = posterHeight
    drawReplay(canvas.getContext('2d'), {
      label: '', headline: '', caption: '', peak: '', footer: '',
      metrics: Array.from({ length: 3 }, () => ['', '']),
      hours: Array(24).fill(0),
    })
    return canvas.toDataURL('image/png').split(',')[1]
  })
  await writeFile('crates/luma-replay/assets/plate.png', Buffer.from(image, 'base64'))
} finally {
  await browser.close()
}
