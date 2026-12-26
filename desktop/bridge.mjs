import { spawn } from 'node:child_process'
import { join } from 'node:path'
import { createConnection } from 'node:net'
import { randomUUID } from 'node:crypto'

export function presence(connect = createConnection) {
  let socket,
    client,
    ready = false,
    latest
  function close() {
    socket?.destroy()
    socket = client = latest = null
    ready = false
  }
  function send(op, obj) {
    const payload = Buffer.from(JSON.stringify(obj)),
      header = Buffer.alloc(8)
    header.writeUInt32LE(op)
    header.writeUInt32LE(payload.length, 4)
    socket.write(Buffer.concat([header, payload]))
  }
  function update() {
    send(1, { cmd: 'SET_ACTIVITY', args: { pid: process.pid, activity: latest }, nonce: randomUUID() })
  }
  return {
    close,
    async publish(id, track) {
      if (!id) {
        close()
        return
      }
      if (!/^\d{17,20}$/.test(id)) throw Error('Проверьте Application ID Discord')
      if (id !== client) close()
      client = id
      const field = (s) =>
        String(s || '')
          .slice(0, 120)
          .padEnd(2, ' ')
      latest = track
        ? {
            type: 2,
            details: field(track.title),
            state: field(track.artist),
            ...(Number.isSafeInteger(track.end) ? { timestamps: { end: track.end } } : {}),
          }
        : null
      if (ready) {
        update()
        return
      }
      if (socket || !latest) return
      await new Promise((resolve, reject) => {
        let buffer = Buffer.alloc(0)
        const pipe = connect('\\\\?\\pipe\\discord-ipc-0')
        socket = pipe
        const timeout = setTimeout(() => pipe.destroy(), 4000)
        pipe.on('connect', () => {
          if (socket === pipe) send(0, { v: 1, client_id: id })
        })
        pipe.on('error', () => {})
        pipe.on('close', () => {
          clearTimeout(timeout)
          if (pipe === socket) close()
          reject(Error('Проверьте Discord и Application ID'))
        })
        pipe.on('data', (data) => {
          if (socket !== pipe) return
          buffer = Buffer.concat([buffer, data])
          if (buffer.length > 1048576) return pipe.destroy()
          while (buffer.length >= 8) {
            const n = buffer.readUInt32LE(4),
              op = buffer.readUInt32LE()
            if (n + 8 > buffer.length) return
            let event
            try {
              event = JSON.parse(buffer.toString('utf8', 8, n + 8))
            } catch {
              return pipe.destroy()
            }
            buffer = buffer.subarray(8 + n)
            if (op === 3) {
              send(4, event)
              continue
            }
            if (op === 2 || event.evt === 'ERROR') return pipe.destroy()
            if (event.evt === 'READY') {
              ready = true
              update()
            }
            if (event.cmd === 'SET_ACTIVITY') {
              clearTimeout(timeout)
              resolve()
            }
          }
        })
      })
    },
  }
}

export function helpers({ utilityProcess, root, send }) {
  let child, owner, waiting, timer, output
  const rpc = presence()
  function cancel() {
    clearTimeout(timer)
    const job = child
    child = null
    job?.kill()
    waiting?.reject(Error('Обработка остановлена'))
    waiting = null
  }
  function stop() {
    const old = output
    output = null
    old?.kill()
  }
  return {
    cleanup() {
      cancel()
      stop()
      rpc.close()
    },
    actions: {
      presence: rpc.publish,
      cancelAI(kind) {
        if (!kind || kind === owner) cancel()
      },
      infer(kind, data) {
        if (waiting || (child && kind !== owner)) throw Error('Дождитесь окончания обработки')
        if (
          kind === 'split'
            ? !(data instanceof Float32Array && data.length === 687960)
            : kind !== 'translate' || typeof data !== 'string' || data.length > 500
        )
          throw Error('Недопустимый формат')
        if (!child) {
          const job = utilityProcess.fork(join(root, 'infer.cjs'), [], {
            serviceName: 'noctlume audio',
            stdio: 'ignore',
          })
          child = job
          owner = kind
          job.on('exit', () => {
            if (child === job) cancel()
          })
          job.on('message', (msg) => {
            if (child !== job || !waiting) return
            const req = waiting
            waiting = null
            clearTimeout(timer)
            if (msg.error) {
              cancel()
              req.reject(Error('Не удалось запустить локальную модель'))
              return
            }
            timer = setTimeout(cancel, 20000)
            req.resolve(msg.result)
          })
        }
        clearTimeout(timer)
        timer = setTimeout(cancel, 120000)
        return new Promise((resolve, reject) => {
          waiting = { resolve, reject }
          child.postMessage({ kind, data })
        })
      },
      exclusive(rate) {
        stop()
        if (!rate) return
        if (![44100, 48000, 88200, 96000, 176400, 192000].includes(rate))
          throw Error('Неподдерживаемая частота')
        return new Promise((resolve, reject) => {
          const proc = spawn(join(root, 'noctlume-output.exe'), [String(rate)], {
            windowsHide: true,
            stdio: ['pipe', 'pipe', 'ignore'],
          })
          output = proc
          const timer = setTimeout(() => proc.kill(), 4500)
          let active = false
          function finish() {
            clearTimeout(timer)
            if (output === proc) {
              output = null
              if (active) send('outputLost')
            }
            reject(Error('Устройство занято или не поддерживает монопольный вывод'))
          }
          proc.once('error', finish)
          proc.once('exit', finish)
          proc.stdin.on('error', () => proc.kill())
          proc.stdout.once('data', (d) => {
            clearTimeout(timer)
            if (!d.toString().startsWith('ready')) return proc.kill()
            active = true
            resolve(true)
          })
        })
      },
      pcm(data) {
        if (
          output &&
          data instanceof Float32Array &&
          data.length === 2048 &&
          output.stdin.writableLength < 65536
        )
          output.stdin.write(Buffer.from(data.buffer, data.byteOffset, data.byteLength))
      },
    },
  }
}
