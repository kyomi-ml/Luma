import { spawn } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { join } from 'node:path'
import { createInterface } from 'node:readline'

export function negotiated(line, expected) {
  const match = /^ready (\d+) (\d+) (\d+) (\d+) (\d+) (.{0,320})$/u.exec(line)
  if (!match) return null
  const [rate, bits, valid, frames, period] = match.slice(1, 6).map(Number)
  if (
    rate !== expected ||
    ![16, 24, 32].includes(bits) ||
    !(valid === bits || (bits === 32 && valid === 24)) ||
    !frames ||
    frames > rate ||
    !period ||
    period > 10000000
  )
    return null
  return { rate, bits, valid, frames, periodMs: period / 10000, device: match[6] }
}

export function wasapi(root, send, launch = spawn) {
  let active
  function stop() {
    const old = active
    active = null
    old?.proc.kill()
  }
  function exclusive(rate) {
    if (!rate) return stop()
    if (![44100, 48000, 88200, 96000, 176400, 192000].includes(rate)) throw Error('Неподдерживаемая частота')
    stop()
    return new Promise((resolve, reject) => {
      const proc = launch(join(root, 'noctlume-output.exe'), [String(rate)], {
        windowsHide: true,
        stdio: ['pipe', 'pipe', 'ignore'],
      })
      const job = { proc, session: randomUUID(), ready: false }
      active = job
      const timer = setTimeout(() => proc.kill(), 4500)
      function finish() {
        clearTimeout(timer)
        if (active === job) {
          active = null
          if (job.ready) send('outputLost', job.session)
        }
        reject(Error('Устройство занято или не поддерживает монопольный вывод'))
      }
      proc.once('error', finish)
      proc.once('exit', finish)
      proc.stdin.on('error', () => proc.kill())
      // stdout chunks can split a line, including a UTF-8 device name.
      const lines = createInterface({ input: proc.stdout, crlfDelay: Infinity })
      lines.on('line', (line) => {
        if (active !== job) return
        if (job.ready) {
          if (line === 'started') send('outputStarted', job.session)
          return
        }
        const format = negotiated(line, rate)
        if (!format) return proc.kill()
        clearTimeout(timer)
        job.ready = true
        resolve({ ...format, session: job.session })
      })
    })
  }
  function pcm(session, data) {
    if (
      !active?.ready ||
      active.session !== session ||
      !(data instanceof Float32Array) ||
      data.length !== 2048
    )
      return false
    const input = active.proc.stdin
    if (!input.writable || input.writableLength >= 65536) return false
    input.write(Buffer.from(data.buffer, data.byteOffset, data.byteLength))
    return true
  }
  return { stop, exclusive, pcm, active: () => !!active }
}
