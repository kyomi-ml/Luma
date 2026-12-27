import { spawn } from 'node:child_process'
import { join } from 'node:path'
import { createInterface } from 'node:readline'
import { negotiated } from './wasapi.mjs'

// A keyed local WAV is the only supported source. Never accept a path or a URL from the renderer.
const badFile = 'Выберите локальный стереофайл WAV с целочисленным PCM 16, 24 или 32 бита.'
const unavailable = 'Устройство изменилось, занято или не поддерживает исходный формат WAV.'
const invalid = 'Не удалось запустить WASAPI Direct.'
const validId = (id) => typeof id === 'string' && /^[a-f0-9-]{36}$/.test(id)
const clean = (value) => typeof value === 'string' && value.length && !/[\u0000-\u001f\u007f]/.test(value)
const level = (value) => Number.isFinite(value) && value >= 0 && value <= 1

export function direct(root, files, send, launch = spawn) {
  let active
  function stop(session, reason = 'stopped') {
    const job = active
    if (!job || job.session !== session) return false
    active = null
    clearTimeout(job.timer)
    job.lines.close()
    job.proc.stdin.destroy()
    if (reason !== 'ended') job.proc.kill()
    if (job.ready) send('directState', { session, reason })
    else job.reject(Error(job.wave ? unavailable : badFile))
    return true
  }
  function shutdown() {
    if (active) stop(active.session)
  }
  function start(session, key, device, at, volume) {
    if (
      active ||
      !validId(session) ||
      !clean(device) ||
      device.length > 1024 ||
      !Number.isFinite(at) ||
      at < 0 ||
      at > 86400 ||
      !level(volume) ||
      volume > 0.25
    )
      throw Error(invalid)
    const file = typeof key === 'string' && Object.hasOwn(files, key) && files[key]
    if (!clean(file) || !/^(?:\\\\\?\\)?[a-z]:[\\/]/i.test(file) || !/\.wav$/i.test(file))
      throw Error(badFile)
    return new Promise((resolve, reject) => {
      const proc = launch(join(root, 'noctlume-output.exe'), ['--direct'], {
        windowsHide: true,
        stdio: ['pipe', 'pipe', 'ignore'],
      })
      const lines = createInterface({ input: proc.stdout, crlfDelay: Infinity })
      const job = { session, proc, lines, reject, ready: false, started: false }
      active = job
      const fail = () => {
        if (active === job) stop(session, 'lost')
      }
      job.timer = setTimeout(fail, 7000)
      proc.once('error', fail)
      proc.once('close', fail)
      proc.stdin.on('error', fail)
      proc.stdout.on('error', fail)
      lines.on('line', (line) => {
        if (active !== job) return
        if (!job.wave) {
          const m = /^wave (\d+) (\d+) (\d+) (\d+) (\d+)$/.exec(line)
          if (!m) return fail()
          const [rate, bits, valid, frames, frame] = m.slice(1).map(Number)
          if (
            ![44100, 48000, 88200, 96000, 176400, 192000].includes(rate) ||
            ![16, 24, 32].includes(bits) ||
            !(bits === valid || (bits === 32 && valid === 24)) ||
            !Number.isSafeInteger(frames) ||
            !frames ||
            frames > 0x3fffffff ||
            !(frame < frames)
          )
            return fail()
          job.wave = { rate, bits, valid, frames, frame }
          return
        }
        if (!job.ready) {
          const format = negotiated(line, job.wave.rate)
          if (!format || format.valid < job.wave.valid) return fail()
          clearTimeout(job.timer)
          job.ready = true
          return resolve({ session, wave: job.wave, format })
        }
        if (line === 'ended') return stop(session, 'ended')
        if (line === 'released') return stop(session)
        const match = /^state ([01]) (\d+) (\d+)$/.exec(line)
        if (!match || +match[2] > job.wave.frames || +match[3] > 1000000) return fail()
        send('directState', {
          session,
          playing: match[1] === '1',
          frame: +match[2],
          gain: +match[3] / 1000000,
        })
      })
      proc.stdin.write([file, device, Math.floor(at * 1000), Math.floor(volume * 1000000), ''].join('\n'))
    })
  }
  function control(session, action, value) {
    const job = active
    if (!job?.ready || job.session !== session) return false
    let cmd
    if (action === 'play' || action === 'pause') cmd = action
    else if (action === 'gain' && job.started && level(value)) cmd = 'gain ' + Math.floor(value * 1000000)
    else if (
      action === 'seek' &&
      Number.isFinite(value) &&
      value >= 0 &&
      value <= job.wave.frames / job.wave.rate
    ) {
      cmd = 'seek ' + Math.min(job.wave.frames - 1, Math.floor(value * job.wave.rate))
    } else return false
    const input = job.proc.stdin
    if (!input.writable || input.writableLength >= 2048) {
      stop(session, 'lost')
      return false
    }
    if (action === 'play') job.started = true
    input.write(cmd + '\n')
    return true
  }
  return { start, control, stop, shutdown, active: () => !!active }
}
