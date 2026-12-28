import { chromium } from 'playwright-core'
import { mkdir, writeFile } from 'node:fs/promises'
import { resolve } from 'node:path'

// Regenerate locally with node scripts/render-vinyl-textures.mjs. Baking the grooves
// and fixed reflections avoids compiling large repeating and conic gradients
// on the first frame of the turntable in a fresh graphics context.
const browser = await chromium.launch({
  channel: 'chrome',
  headless: true,
  args: ['--disable-background-networking', '--mute-audio'],
})
try {
  const path = resolve(import.meta.dirname, '../src/vinyl')
  await mkdir(path, { recursive: true })
  const page = await browser.newPage({ serviceWorkers: 'block' })
  const output = await page.evaluate(() => {
    const vinyl = {
      black: ['#151515', '#181818', '#050505', '#282828'],
      graphite: ['#424242', '#505050', '#343434', '#525252'],
      silver: ['#acacac', '#b9b9b9', '#919191', '#ccc'],
    }
    const shimmer = [
      [0, '#fff0'],
      [0.1, '#fffe'],
      [0.13, '#fff6'],
      [0.16, '#fff0'],
      [0.33, '#fff0'],
      [0.42, '#fff8'],
      [0.45, '#fff0'],
      [0.51, '#fff0'],
      [0.59, '#fff8'],
      [0.63, '#fff3'],
      [0.68, '#fff0'],
      [0.84, '#fff0'],
      [0.92, '#fffa'],
      [1, '#fff0'],
    ]
    const silver = [
      [0, '#555'],
      [0.11, '#fff'],
      [0.14, '#ddd'],
      [0.2, '#888'],
      [0.35, '#444'],
      [0.43, '#fff'],
      [0.49, '#999'],
      [0.56, '#555'],
      [0.62, '#fff'],
      [0.68, '#ccc'],
      [0.82, '#555'],
      [0.92, '#fff'],
      [1, '#555'],
    ]

    const textures = {}
    for (const [material, colors] of Object.entries(vinyl)) {
      const canvas = document.createElement('canvas')
      canvas.width = canvas.height = 768
      const ctx = canvas.getContext('2d', { willReadFrequently: true })
      if (!ctx) throw new Error('Canvas 2D is unavailable')
      const r = canvas.width / 2
      ctx.translate(r, r)
      ctx.beginPath()
      ctx.arc(0, 0, r, 0, Math.PI * 2)
      ctx.clip()
      const fill = (gradient, stops) => {
        for (const [at, color] of stops) gradient.addColorStop(at, color)
        ctx.fillStyle = gradient
        ctx.fillRect(-r, -r, r * 2, r * 2)
      }
      ctx.globalAlpha = material === 'silver' ? 0.63 : 0.43
      fill(ctx.createConicGradient((-65 * Math.PI) / 180, 0, 0), material === 'silver' ? silver : shimmer)
      ctx.globalAlpha = 1
      ctx.globalCompositeOperation = 'destination-in'
      fill(ctx.createRadialGradient(0, 0, 0, 0, 0, r), [
        [0.33, '#0000'],
        [0.7, '#000'],
        [0.98, '#000e'],
        [1, '#0000'],
      ])
      ctx.globalCompositeOperation = 'destination-over'
      const grooves = ctx.createRadialGradient(0, 0, 0, 0, 0, r)
      const count = material === 'black' ? 100 : 71
      const positions = material === 'black' ? [0, 0.62, 0.86, 1] : [0, 0.56, 0.8, 1]
      for (let i = 0; i < count; i++)
        positions.forEach((offset, j) => grooves.addColorStop((i + offset) / count, colors[j]))
      ctx.fillStyle = grooves
      ctx.fillRect(-r, -r, r * 2, r * 2)

      const image = canvas.toDataURL('image/webp', 0.98)
      if (!image.startsWith('data:image/webp;base64,')) throw new Error('WebP encoding is unavailable')
      textures[material] = image.split(',')[1]
    }
    return textures
  })
  for (const [name, value] of Object.entries(output)) {
    const bytes = Buffer.from(value, 'base64')
    console.log(name, bytes.length)
    await writeFile(resolve(path, name + '.webp'), bytes)
  }
} finally {
  await browser.close()
}
