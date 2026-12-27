import assert from 'node:assert/strict'
import { join } from 'node:path'
import { writeFileSync, statSync } from 'node:fs'

const rate = 48000
// Filtered noise, panned along the camera's path. Only the optional local WAV
// supplies music. No soundtrack is read from older release media.
function foley(file) {
  const pcm = new Float32Array(rate * 30 * 2)
  let seed = 396
  const noise = () => (seed = (seed * 16807) % 2147483647) / 1073741824 - 1
  function move(at, seconds, gain, direction) {
    let high = 0,
      low = 0,
      bass = 0,
      air = 0
    const frames = Math.round(seconds * rate)
    for (let i = 0; i < frames; i++) {
      const p = i / frames,
        j = 2 * (Math.round((at - 0.56 * seconds) * rate) + i)
      if (j < 0 || j + 1 >= pcm.length) continue
      const peak = Math.sin(Math.PI * p) ** 3
      const envelope = peak * Math.exp(-(((p - 0.6) * 3.1) ** 2))
      const x = noise()
      low += 0.027 * (x - low)
      bass += 0.004 * (low - bass)
      high += (0.036 + 0.19 * peak) * (x - high)
      air += 0.34 * (high - air)
      const wave = ((air - low) * 0.48 + bass * 2.7) * gain * envelope
      const pan = (0.5 + direction * 0.46 * (2 * p - 1)) * Math.PI * 0.5
      pcm[j] += wave * Math.cos(pan)
      pcm[j + 1] += wave * Math.sin(pan)
    }
  }
  for (const cue of [
    [0.41, 0.72, 0.28, 1],
    [1.94, 0.85, 0.58, -1],
    [2.67, 0.66, 0.41, 1],
    [4.62, 0.73, 0.46, -1],
    [5.93, 0.7, 0.52, -1],
    [7.14, 0.47, 0.3, 1],
    [8.27, 0.74, 0.36, 1],
    [9.94, 0.67, 0.5, -1],
    [10.62, 0.48, 0.27, 1],
    [12.28, 0.6, 0.46, -1],
    [13.93, 0.65, 0.52, 1],
    [14.68, 0.56, 0.25, 1],
    [16.02, 0.92, 0.21, -1],
    [17.93, 0.94, 0.33, -1],
    [19.9, 0.87, 0.23, 1],
    [21.98, 0.85, 0.46, 1],
    [22.57, 0.82, 0.39, -1],
    [23.97, 0.78, 0.62, -1],
    [25.88, 0.96, 0.35, 1],
    [27.73, 1.22, 0.6, 1],
    [28.19, 0.41, 0.19, -1],
  ])
    move(...cue)
  for (let n = 0; n < 6; n++) move(4.84 + n * 0.183, 0.32, 0.19, -1)
  writeFileSync(file, Buffer.from(pcm.buffer))
}

function master({ work, run }, video) {
  const output = join(work, 'preview.mp4')
  const air = join(work, 'camera.f32le')
  foley(air)
  const args = ['-i', video, '-f', 'f32le', '-ac', '2', '-ar', String(rate), '-i', air]
  const graph = ['[1:a]highpass=f=48[air]']
  const mix = ['[air]']
  let next = 2
  if (process.env.NOCTLUME_SCORE) {
    args.push('-i', process.env.NOCTLUME_SCORE)
    graph.push('[' + next + ':a]aresample=48000,atrim=duration=30,afade=in:d=0.02,afade=out:st=29.47:d=0.52[bed]')
    next++
    mix.push('[bed]')
  }
  const bank = new Map()
  function click(name, t, db) {
    if (!bank.has(name)) {
      bank.set(name, next++)
      args.push('-i', join('public', 'sounds', name + '.mp3'))
    }
    const label = '[cue' + mix.length + ']'
    graph.push(
      '[' + bank.get(name) + ':a]aresample=48000,volume=' + db + 'dB,adelay=' + Math.round(t * 1000) + ':all=1' + label,
    )
    mix.push(label)
  }
  for (const cue of [
    ['glass_soft', 0.39, 1],
    ['fullscreen_enter', 1.72, -6],
    ['glass_press', 2.16, 4],
    ['menu_open', 6, 1],
    ['glass_press', 6.96, 3],
    ['glass_soft', 8.39, 3],
    ['tab_change', 10, 3],
    ['toggle_on', 10.61, 1],
    ['slider_edge', 11.92, 2],
    ['glass_soft', 12.46, 4],
    ['tab_change', 14, 1],
    ['glass_press', 14.71, 0],
    ['export_file', 16.12, -2],
    ['glass_soft', 18.02, -1],
    ['fullscreen_exit', 19.96, -8],
    ['maximize', 22.42, -5],
    ['forward', 23.92, 5],
    ['glass_soft', 25.98, 2],
    ['success', 28.08, 0],
  ])
    click(...cue)
  for (let i = 0; i < 6; i++) click('glass_soft', 4.85 + i * 0.183, -4)
  graph.push(
    mix.join('') +
      'amix=inputs=' +
      mix.length +
      ':duration=first:normalize=0,volume=1.6dB,alimiter=limit=0.81:attack=4:release=90:level=0:latency=1,atrim=duration=30[mix]',
  )
  run([
    ...args,
    '-filter_complex',
    graph.join(';'),
    '-map',
    '0:v:0',
    '-map',
    '[mix]',
    '-map_metadata',
    '-1',
    '-c:v',
    'copy',
    '-ac',
    '2',
    '-ar',
    '48000',
    '-c:a',
    'aac',
    '-b:a',
    '224k',
    '-movflags',
    '+faststart',
    output,
  ])
  run(['-xerror', '-i', output, '-map', '0:v:0', '-map', '0:a:0', '-f', 'null', '-'])
  assert(statSync(output).size < 24 * 1024 * 1024)
  console.log(
    'PASS 30s H.264 + stereo AAC',
    process.env.NOCTLUME_SCORE ? 'with score' : 'effects only',
    statSync(output).size,
  )
}

function teaser({ work, run }, video) {
  const out = join(work, 'preview.gif')
  // Finish at the instant the mark turns edge-on. The opening camera then
  // continues the rotation. Select the most active moments from the 30s cut.
  const cuts = [
    [0, 1.88],
    [2.14, 3.98],
    [10.78, 12.76],
    [18.54, 20.31],
    [26.6, 27.75],
  ]
  for (const [w, fps, colors] of [
    [736, 16, 128],
    [688, 14, 112],
    [640, 13, 96],
    [576, 12, 80],
  ]) {
    const slices = cuts.map(([a, b], n) => '[0:v]trim=start=' + a + ':end=' + b + ',setpts=PTS-STARTPTS[s' + n + ']')
    const joiner =
      cuts.map((_, n) => '[s' + n + ']').join('') +
      'concat=n=' +
      cuts.length +
      ':v=1:a=0,setpts=PTS*.88,fps=' +
      fps +
      ',scale=' +
      w +
      ':-2:flags=lanczos,split[a][b];[a]palettegen=max_colors=' +
      colors +
      '[p];[b][p]paletteuse=dither=none:diff_mode=rectangle'
    run(['-i', video, '-filter_complex', [...slices, joiner].join(';'), '-loop', '0', out])
    if (statSync(out).size < 9_750_000) break
  }
  assert(statSync(out).size < 10 * 1024 * 1024)
  run(['-xerror', '-i', out, '-f', 'null', '-'])
  console.log('PASS silent GIF', statSync(out).size)
}

export function finish(config) {
  const video = join(config.work, 'motion.mp4')
  if (config.step('finish')) master(config, video)
  if (config.step('gif')) teaser(config, video)
}
