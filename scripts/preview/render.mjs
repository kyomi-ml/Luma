import { makeStage } from './stage.mjs'
import { spawn, execFileSync } from 'node:child_process'
import { once } from 'node:events'
import { join } from 'node:path'
import { readFileSync, writeFileSync, statSync, copyFileSync } from 'node:fs'
import assert from 'node:assert/strict'

export async function render(page, work, out, { frames, clips, version }) {
  assert.equal(clips.length, 6)
  const data = (file, type = 'png') =>
    'data:image/' + type + ';base64,' + readFileSync(file).toString('base64')
  await page.evaluate(makeStage, { logo: data('public/noctlume.svg', 'svg+xml'), version })
  const ffmpeg =
    process.env.FFMPEG ||
    execFileSync('python', ['-c', 'import imageio_ffmpeg;print(imageio_ffmpeg.get_ffmpeg_exe())'], {
      encoding: 'utf8',
    }).trim()
  const common = ['-hide_banner', '-loglevel', 'error', '-y']
  const run = (args) => execFileSync(ffmpeg, [...common, ...args], { windowsHide: true })
  const film = join(work, 'motion.mp4')
  const gif = join(work, 'motion.gif')
  const fps = 30
  // The cut points and end frame are locked to the score. Adapt each capture to its own shot.
  const cuts = [0, 134, 279, 413, 547, 681, 815, 889]
  // Keep the original open panel on the moving display through its caption.
  // The return action plays during the next dolly, after the type has cleared.
  const holds = { 1: [0.84, 0.92], 2: [0.399, 0.893], 3: [0.706, 0.964], 4: [0.596, 0.959] }
  function sourcePosition(shot, phase) {
    if (!holds[shot]) return phase
    const [pause, resume] = holds[shot]
    if (phase <= pause) return phase
    if (phase <= resume) return pause
    return pause + ((1 - pause) * (phase - resume)) / (1 - resume)
  }
  const draw = async (f) => {
    const t = f / fps
    const n = Math.min(5, cuts.findIndex((next) => next > f) - 1)
    const clip = clips[n]
    const fraction = Math.min(1, (f - cuts[n]) / (cuts[n + 1] - cuts[n]))
    const timestamp = clip.start + sourcePosition(n, fraction) * (clip.end - clip.start)
    let j = 0
    while (j + 1 < frames.length && frames[j + 1] < timestamp) j++
    if (j + 1 < frames.length && timestamp - frames[j] > frames[j + 1] - timestamp) j++
    const image = t < 27.13 ? data(join(work, 'frames', j + '.jpg'), 'jpeg') : null
    const url = await page.evaluate((opts) => window.draw(opts), { image, t })
    return Buffer.from(url.split(',')[1], 'base64')
  }
  if (process.argv.includes('--storyboard')) {
    const marks = [
      0, 0.85, 1.58, 2.52, 3.8, 4.7, 5.8, 6.21, 6.86, 7.58, 8.48, 9.52, 10.22, 11.67, 12.76, 13.83, 14.64,
      15.55, 16.56, 17.4, 18.48, 19.5, 20.49, 21.8, 22.94, 23.61, 24.88, 26.24, 26.89, 27.23, 27.7, 29.52,
    ]
    for (const [i, t] of marks.entries())
      writeFileSync(join(work, 'shot' + i + '.jpg'), await draw(Math.round(t * fps)))
    run([
      '-i',
      join(work, 'shot%d.jpg'),
      '-vf',
      'scale=440:-2,tile=4x8',
      '-frames:v',
      '1',
      join(work, 'storyboard.png'),
    ])
    return
  }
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
        String(fps),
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
        '-maxrate',
        '4500k',
        '-bufsize',
        '6000k',
        '-pix_fmt',
        'yuv420p',
        '-movflags',
        '+faststart',
        film,
      ],
      { windowsHide: true, stdio: ['pipe', 'ignore', 'inherit'] },
    )
    const done = once(child, 'close')
    try {
      for (let f = 0; f < cuts.at(-1); f++) {
        if (!child.stdin.write(await draw(f))) await once(child.stdin, 'drain')
        if (cuts.includes(f + 1)) console.log('Frame', f + 1)
      }
    } finally {
      child.stdin.end()
    }
    assert.equal((await done)[0], 0)
  }
  assert(statSync(film).size < 20_000_000)
  // Match the endpoints exactly by retracing the opening move without a repeated turnaround frame.
  for (const [width, rate] of [
    [672, 14],
    [624, 13],
    [576, 12],
    [528, 10],
  ]) {
    const count = Math.floor(rate * 3.76)
    const graph =
      'fps=' +
      rate +
      ',scale=' +
      width +
      ':-2:flags=lanczos,trim=end_frame=' +
      count +
      ',split[c][d];' +
      '[d]reverse,trim=start_frame=1:end_frame=' +
      (count - 1) +
      ',setpts=PTS-STARTPTS[back];' +
      '[c][back]concat=n=2:v=1:a=0,split[a][b];' +
      '[a]palettegen=max_colors=80:stats_mode=full[p];[b][p]paletteuse=dither=none:diff_mode=rectangle'
    run(['-t', '3.85', '-i', film, '-filter_complex', graph, '-loop', '0', gif])
    if (statSync(gif).size < 7_000_000) break
  }
  assert(statSync(gif).size < 7_000_000)
  for (const f of [film, gif]) {
    run(['-xerror', '-i', f, '-f', 'null', '-'])
    console.log(f, statSync(f).size, 'bytes, decode OK')
  }
  copyFileSync(gif, join(out, 'preview.gif'))
  return film
}
