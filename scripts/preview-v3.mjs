// Run from the repository root after npm run build. A browser-only fixture
// captures our real Vite bundle. No account, WebView profile or network.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { cpSync, mkdirSync, readFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { chromium } from 'playwright-core'

const work = resolve('.cache/aaa-video')
const version = process.env.NOCTLUME_PREVIEW_VERSION || JSON.parse(readFileSync('package.json')).version
const steps = process.argv.slice(2)
const step = (s) => !steps.length || steps.includes('--' + s)
const ffmpeg =
  process.env.FFMPEG ||
  execFileSync('python', ['-c', 'import imageio_ffmpeg;print(imageio_ffmpeg.get_ffmpeg_exe())'], {
    encoding: 'utf8',
  }).trim()
const run = (args) => execFileSync(ffmpeg, ['-hide_banner', '-v', 'error', '-y', ...args], { windowsHide: true })
for (const name of ['', 'shots', 'board']) mkdirSync(join(work, name), { recursive: true })
const config = { work, version, ffmpeg, run, step }
if (step('capture') || step('board') || step('render')) {
  const browser = await chromium.launch({
    channel: process.env.PLAYWRIGHT_BROWSERS_PATH ? undefined : 'chrome',
    headless: true,
    args: ['--mute-audio', '--disable-background-networking', '--autoplay-policy=no-user-gesture-required'],
  })
  try {
    if (step('capture')) {
      const dist = (process.env.NOCTLUME_TEST_DIST = join(work, 'dist'))
      if (!steps.includes('--reuse-dist')) cpSync('dist', dist, { recursive: true })
      const script = readFileSync(join(dist, 'index.html'), 'utf8').match(/src="\.\/(assets\/index-[\w-]+\.js)"/)[1]
      assert(readFileSync(join(dist, script), 'utf8').includes(version), 'Build the current version first')
      const { record } = await import('./preview/capture-v3.mjs')
      await record(browser, config)
    }
    if (step('board') || step('render')) {
      const { compose } = await import('./preview/film-v3.mjs')
      await compose(browser, config)
    }
  } finally {
    await browser.close()
  }
}
if (step('gif') || step('finish')) {
  const { finish } = await import('./preview/finish-v3.mjs')
  finish(config)
}
