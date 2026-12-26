import { makeStage } from './stage.mjs'
import { spawn, execFileSync } from 'node:child_process'
import { once } from 'node:events'
import { join } from 'node:path'
import { readFileSync, writeFileSync, statSync } from 'node:fs'
import assert from 'node:assert/strict'

export async function render(page, work, out, { frames, clips, version }) {
  assert.equal(clips.length, 6)
  const data = (file, type = 'png') =>
    'data:image/' + type + ';base64,' + readFileSync(file).toString('base64')
  const bytes = (url) => Buffer.from(url.split(',')[1], 'base64')
  await page.evaluate(makeStage, { logo: data('public/noctlume.svg', 'svg+xml'), version })
  const draw = (opts) => page.evaluate((opts) => window.draw(opts), opts).then(bytes)
  writeFileSync(
    join(out, 'hero.png'),
    await draw({ image: data(join(out, 'home.png')), hero: true, scene: 0, t: 1, d: 4 }),
  )
  console.log('Hero ready')
  if (process.argv.includes('--hero')) return
  const ffmpeg =
    process.env.FFMPEG ||
    execFileSync('python', ['-c', 'import imageio_ffmpeg;print(imageio_ffmpeg.get_ffmpeg_exe())'], {
      encoding: 'utf8',
    }).trim()
  const common = ['-hide_banner', '-loglevel', 'error', '-y']
  const film = join(out, 'preview.mp4')
  const gif = join(out, 'preview.gif')
  const rate = 30
  if (!process.argv.includes('--gif')) {
    const child = spawn(
      ffmpeg,
      [
        ...common,
        '-f',
        'image2pipe',
        '-c:v',
        'mjpeg',
        '-framerate',
        String(rate),
        '-i',
        'pipe:0',
        '-an',
        '-vf',
        'scale=in_range=full:out_range=tv:out_color_matrix=bt709,format=yuv420p',
        '-color_range',
        'tv',
        '-colorspace',
        'bt709',
        '-c:v',
        'libx264',
        '-preset',
        'veryfast',
        '-threads',
        '5',
        '-crf',
        '17',
        '-pix_fmt',
        'yuv420p',
        '-movflags',
        '+faststart',
        film,
      ],
      { windowsHide: true, stdio: ['pipe', 'ignore', 'inherit'] },
    )
    const done = once(child, 'close')
    let j = 0
    try {
      for (let i = 0; i < clips.length; i++) {
        const clip = clips[i]
        const d = (clip.end - clip.start) / 1000
        const length = d + (i === clips.length - 1 ? 2.45 : 0)
        for (let f = 0; f < Math.round(rate * length); f++) {
          const t = f / rate
          const timestamp = clip.start + Math.min(t, d) * 1000
          while (j + 1 < frames.length && frames[j + 1] <= timestamp) j++
          const image = data(join(work, 'frames', j + '.jpg'), 'jpeg')
          const jpg = await draw({ image, scene: i, t, d, tail: t - d })
          if (!child.stdin.write(jpg)) await once(child.stdin, 'drain')
        }
        console.log('Encoded', clip.name)
      }
    } finally {
      child.stdin.end()
    }
    assert.equal((await done)[0], 0)
  }
  assert(statSync(film).size < 20_000_000)
  const run = (args) => execFileSync(ffmpeg, [...common, ...args], { windowsHide: true })
  for (const [width, fps] of [
    [944, 14],
    [864, 12],
    [800, 10],
  ]) {
    const stop = Math.min(9.6, (clips[1].end - clips[0].start) / 1000 - 0.06)
    const graph =
      '[0:v]fps=' +
      fps +
      ',scale=' +
      width +
      ':-2:flags=lanczos,format=yuv444p,split[c][d];' +
      '[c]trim=start=0.6,setpts=PTS-STARTPTS[u];[d]trim=end=0.6,setpts=PTS-STARTPTS[v];' +
      '[u][v]xfade=transition=fade:duration=0.45:offset=' +
      (stop - 1.05) +
      '[loop];' +
      '[1:v]scale=' +
      width +
      ':-2:flags=lanczos,crop=iw*0.267:ih:0:0[title];' +
      '[loop][title]overlay,split[a][b];' +
      '[a]palettegen=max_colors=140:stats_mode=full[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle'
    run([
      '-t',
      String(stop),
      '-i',
      film,
      '-i',
      join(out, 'hero.png'),
      '-filter_complex',
      graph,
      '-loop',
      '0',
      gif,
    ])
    if (statSync(gif).size < 7_000_000) break
  }
  assert(statSync(gif).size < 7_000_000)
  for (const f of [film, gif]) {
    run(['-xerror', '-i', f, '-f', 'null', '-'])
    console.log(f, statSync(f).size, 'bytes, decode OK')
  }
}
