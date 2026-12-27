import assert from 'node:assert/strict'
import { join } from 'node:path'
import { readFileSync, writeFileSync, statSync } from 'node:fs'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { makeStage } from './stage.mjs'
import { setupCinema } from './cinema-v3.mjs'

export async function compose(browser, { work, version, ffmpeg, run, step }) {
  const page = await browser.newPage()
  const shots = JSON.parse(readFileSync(join(work, 'capture.json')))
  assert.equal(shots.version, version)
  const data = (file, type) => 'data:image/' + type + ';base64,' + readFileSync(file).toString('base64')
  const texture = (file, type = 'jpeg') => data(join(work, 'shots', file + (type === 'jpeg' ? '.jpg' : '.png')), type)
  const assets = Object.fromEntries(
    ['home', 'start', 'prompt', 'sense', 'week', 'replay', 'eq', 'peq', 'files'].map((key) => [key, texture(key)]),
  )
  for (let n = 0; n < 6; n++) assets['art' + n] = texture('art' + n, 'png')
  assets.card = texture('card', 'png')
  await page.evaluate(makeStage, { logo: data('public/noctlume.svg', 'svg+xml'), studio: true })
  await page.evaluate(setupCinema, { assets, series: version.split('.').slice(0, 2).join('.') })
  async function draw(f) {
    const t = f / 30
    const moving =
      t >= 18 && t < 22
        ? 'spin' + ((f - 540) % 54)
        : t >= 10.67 && t < 11.98
          ? 'gain' + Math.max(0, Math.min(36, f - 322))
          : null
    const encoded = await page.evaluate(([i, img]) => window.frame(i, img), [f, moving && texture(moving)])
    return Buffer.from(encoded.split(',')[1], 'base64')
  }
  if (step('board')) {
    const marks = [
      0.2, 1.05, 2.25, 3.54, 4.76, 5.55, 6.43, 7.53, 8.94, 10.43, 11.38, 12.96, 14.24, 15.28, 16.9, 18.57, 19.6, 20.78,
      22.95, 23.91, 24.98, 26.64, 28.28, 29.67,
    ]
    for (const [i, t] of marks.entries()) writeFileSync(join(work, 'board', i + '.jpg'), await draw(Math.round(t * 30)))
    run([
      '-i',
      join(work, 'board', '%d.jpg'),
      '-vf',
      'scale=480:270,tile=4x6',
      '-frames:v',
      '1',
      join(work, 'board.jpg'),
    ])
    console.log('Storyboard ready')
  }
  if (!step('render')) return
  const path = join(work, 'motion.mp4')
  const child = spawn(
    ffmpeg,
    [
      '-hide_banner',
      '-v',
      'error',
      '-y',
      '-f',
      'image2pipe',
      '-c:v',
      'mjpeg',
      '-framerate',
      '30',
      '-i',
      'pipe:0',
      '-vf',
      'scale=in_range=full:out_range=tv:out_color_matrix=bt709,format=yuv420p',
      '-an',
      '-c:v',
      'libx264',
      '-preset',
      'veryfast',
      '-threads',
      '6',
      '-crf',
      '16',
      '-maxrate',
      '5500k',
      '-bufsize',
      '6300k',
      '-color_range',
      'tv',
      '-colorspace',
      'bt709',
      '-movflags',
      '+faststart',
      path,
    ],
    { windowsHide: true, stdio: ['pipe', 'ignore', 'inherit'] },
  )
  const done = once(child, 'close')
  const start = Date.now()
  try {
    for (let i = 0; i < 900; i++) {
      if (!child.stdin.write(await draw(i))) await once(child.stdin, 'drain')
      if ((i + 1) % 30 === 0)
        console.log('Rendered', i + 1, '/ 900 in', Math.round((Date.now() - start) / 1000), 'seconds')
    }
  } finally {
    child.stdin.end()
  }
  assert.equal((await done)[0], 0)
  assert(statSync(path).size < 23 * 1024 * 1024)
  run(['-xerror', '-i', path, '-f', 'null', '-'])
}
