// Render the original vector at each Windows resource size. No browser needed at install time.
import { chromium } from 'playwright-core'
import { readFileSync, writeFileSync } from 'node:fs'
import { drawSignal } from '../src/brandMark.mjs'

const commands = []
const add = (name) => (...pixels) => commands.push(name + pixels.map((x) => +x.toFixed(1)).join(' '))
drawSignal({ moveTo: add('M'), lineTo: add('L'), quadraticCurveTo: add('Q'), closePath: add('Z') })
const file = 'public/noctlume.svg'
const source = readFileSync(file, 'utf8')
if (!source.includes('<path id="signal"')) throw Error('Missing noctlume mark')
const output = source.replace(/(<path id="signal" d=")[^"]+/, '$1' + commands.join(''))
if (output !== source) writeFileSync(file, output)

const browser = await chromium.launch({ channel: process.env.ICON_BROWSER || 'chrome', headless: true })
try {
  const p = await browser.newPage()
  const vector = 'data:image/svg+xml;base64,' + readFileSync('public/noctlume.svg').toString('base64')
  const sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
  const header = Buffer.alloc(6 + sizes.length * 16)
  header.writeUInt16LE(1, 2)
  header.writeUInt16LE(sizes.length, 4)
  let offset = header.length
  const files = [header]
  for (const [i, size] of [...sizes, 1024].entries()) {
    const png = Buffer.from(
      await p.evaluate(
        async ({ vector, size }) => {
          const image = new Image()
          image.src = vector
          await image.decode()
          const surface = document.createElement('canvas')
          surface.width = surface.height = size
          surface.getContext('2d').drawImage(image, 0, 0, size, size)
          return surface.toDataURL().split(',')[1]
        },
        { vector, size },
      ),
      'base64',
    )
    if (size === 1024) {
      writeFileSync('src-tauri/noctlume.png', png)
      continue
    }
    const at = 6 + i * 16
    header[at] = header[at + 1] = size % 256
    header.writeUInt16LE(1, at + 4)
    header.writeUInt16LE(32, at + 6)
    header.writeUInt32LE(png.length, at + 8)
    header.writeUInt32LE(offset, at + 12)
    offset += png.length
    files.push(png)
  }
  writeFileSync('public/icon.ico', Buffer.concat(files))
} finally {
  await browser.close()
}
