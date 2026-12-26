import { execFileSync } from 'node:child_process'
import { existsSync, readdirSync, renameSync, writeFileSync, statSync } from 'node:fs'
import { join } from 'node:path'

const ffmpeg =
  process.env.FFMPEG ||
  execFileSync('python', ['-c', 'import imageio_ffmpeg;print(imageio_ffmpeg.get_ffmpeg_exe())'], {
    encoding: 'utf8',
  }).trim()
const run = (args) =>
  execFileSync(ffmpeg, ['-hide_banner', '-v', 'error', '-y', ...args], { windowsHide: true })
const wavIn = (dir) => {
  if (!existsSync(dir)) return
  const files = readdirSync(dir).filter((n) => n.endsWith('.wav'))
  if (files.length === 1) return join(dir, files[0])
}

// Timings are relative to the six scenes of the 1.0 film. The music is an original
// instrumental cue. The input recordings stay outside the source distribution.
export function mix(work) {
  const dir = join(work, 'sound')
  const score = process.env.NOCTLUME_SCORE || wavIn(dir)
  const air = process.env.NOCTLUME_SWEEPS || wavIn(join(dir, 'sfx'))
  if (!score || !air) return
  const inputs = ['-i', score, '-i', air]
  const graph = ['[0:a]aresample=48000,volume=-0.65dB,afade=in:d=0.012,afade=out:st=29.1:d=0.48[bed]']
  const outputs = ['[bed]']
  function cue(source, at, level, chain = '') {
    const id = 'cue' + outputs.length
    const delay = Math.round(at * 1000)
    graph.push(
      '[' +
        source +
        ':a]' +
        chain +
        'aresample=48000,volume=' +
        level +
        'dB,adelay=' +
        delay +
        ':all=1[' +
        id +
        ']',
    )
    outputs.push('[' + id + ']')
  }
  const sounds = new Map()
  function click(name, t, db = 0) {
    if (!sounds.has(name)) {
      sounds.set(name, inputs.length / 2)
      inputs.push('-i', join('public', 'sounds', name + '.mp3'))
    }
    cue(sounds.get(name), t, db)
  }
  function sweep(t, part, gain, rate = 1, reverse = false) {
    const [a, b] = [
      [0.1, 1.56],
      [2.12, 2.95],
      [4.01, 5.27],
    ][part]
    const filter =
      'atrim=start=' +
      a +
      ':end=' +
      b +
      ',asetpts=PTS-STARTPTS,' +
      (reverse ? 'areverse,' : '') +
      'highpass=f=42,asetrate=' +
      Math.round(48000 * rate) +
      ',afade=in:d=0.03,afade=out:st=' +
      ((b - a) / rate - 0.08) +
      ':d=0.07,'
    cue(1, t, gain, filter)
  }
  click('glass_press', 0.86, 3)
  sweep(0.82, 0, 9, 1.12)
  click('fullscreen_enter', 1.72, -6)
  sweep(3.63, 2, -7, 1.09)
  click('menu_open', 4.74, 2)
  click('glass_soft', 6.19, 3)
  sweep(6.32, 1, 29, 0.88)
  sweep(8.66, 0, 9, 1.45, true)
  click('tab_change', 9.59, 2)
  sweep(10.49, 0, 7, 1.34)
  click('back', 13.31, -1)
  sweep(13.13, 1, 28, 1.22, true)
  click('menu_open', 14.04, 2)
  click('glass_press', 14.99, 2)
  click('glass_soft', 15.78, 4)
  sweep(15.85, 0, 8, 1.15)
  sweep(17.67, 2, -10, 1.42)
  click('tab_change', 18.51, 1.5)
  click('toggle_on', 19.63, 1)
  click('slider_edge', 20.28, 1.5)
  sweep(20.35, 0, 9, 1.25)
  sweep(22.28, 1, 28, 0.84, true)
  click('fullscreen_enter', 22.83, -3)
  click('glass_press', 24.53, 2)
  sweep(25.02, 0, 11, 0.9)
  sweep(26.56, 2, -5, 1.06)
  click('success', 27.64, -3)
  graph.push(
    outputs.join('') +
      'amix=inputs=' +
      outputs.length +
      ':duration=longest:normalize=0,volume=1.6dB,alimiter=limit=0.80:attack=4:release=90:level=0:latency=1,apad,atrim=duration=29.634[master]',
  )
  const path = join(work, 'mix.wav')
  writeFileSync(join(work, 'mix.filter'), graph.join(';\n'))
  run([
    ...inputs,
    '-filter_complex',
    graph.join(';'),
    '-map',
    '[master]',
    '-ac',
    '2',
    '-ar',
    '48000',
    '-c:a',
    'pcm_s24le',
    path,
  ])
  return path
}

export function finish(work, out) {
  const film = join(work, 'motion.mp4')
  const final = join(out, 'preview.mp4')
  const audio = mix(work)
  if (!audio && !existsSync(final)) throw Error('Provide the existing preview.mp4 or new local mix sources.')
  const temp = join(work, 'final-with-sound.mp4')
  run([
    '-i',
    film,
    '-i',
    audio || final,
    '-map',
    '0:v:0',
    '-map',
    '1:a:0',
    '-map_metadata',
    '-1',
    '-c:v',
    'copy',
    ...(audio ? ['-c:a', 'aac', '-b:a', '224k'] : ['-c:a', 'copy']),
    '-movflags',
    '+faststart',
    temp,
  ])
  run(['-xerror', '-i', temp, '-map', '0:v:0', '-map', '0:a:0', '-f', 'null', '-'])
  renameSync(temp, final)
  console.log('Video with stereo soundtrack', statSync(final).size, 'bytes')
}
