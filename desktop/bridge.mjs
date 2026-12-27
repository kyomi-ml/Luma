import { wasapi } from './wasapi.mjs'
import { direct } from './direct.mjs'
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

export function helpers({ utilityProcess, root, send, files = {} }) {
  let child, owner, waiting, timer
  const audio = wasapi(root, send)
  const native = direct(root, files, send)
  const rpc = presence()
  const stopped = (code) => Object.assign(Error('Обработка остановлена'), { code })
  function cancel(reason = 'AI_CANCELLED') {
    clearTimeout(timer)
    const job = child
    child = null
    owner = null
    waiting?.reject(stopped(reason))
    waiting = null
    try {
      job?.kill()
    } catch {
      // The process may already be gone. The request has been settled.
    }
  }
  return {
    stopDirect: native.shutdown,
    cleanup() {
      cancel()
      native.shutdown()
      audio.stop()
      rpc.close()
    },
    actions: {
      presence: rpc.publish,
      cancelAI(kind) {
        if (!kind || kind === owner) cancel()
      },
      infer(kind, data) {
        if (waiting) throw Object.assign(Error('Дождитесь окончания обработки'), { code: 'AI_BUSY' })
        if (
          kind === 'split'
            ? !(data instanceof Float32Array && data.length === 687960)
            : kind !== 'translate' || typeof data !== 'string' || data.length > 500
        )
          throw Error('Недопустимый формат')
        // An idle process may still hold the previous model during the warm period.
        // Rotate it before loading a different model. A late exit belongs to the old process.
        if (child && kind !== owner) cancel()
        if (!child) {
          let job
          try {
            job = utilityProcess.fork(join(root, 'infer.cjs'), [], {
              serviceName: 'noctlume audio',
              stdio: 'ignore',
            })
          } catch {
            return Promise.reject(stopped('AI_EXIT'))
          }
          child = job
          owner = kind
          const failed = () => {
            if (child === job) cancel('AI_EXIT')
          }
          job.on('error', failed)
          job.on('exit', failed)
          job.on('disconnect', failed)
          job.on('message', (msg) => {
            if (child !== job || !waiting) return
            const req = waiting
            waiting = null
            clearTimeout(timer)
            if (msg.error) {
              cancel()
              req.reject(Object.assign(Error('Не удалось запустить локальную модель'), { code: 'AI_LOAD' }))
              return
            }
            timer = setTimeout(cancel, 20000)
            req.resolve(msg.result)
          })
        }
        clearTimeout(timer)
        timer = setTimeout(() => cancel('AI_TIMEOUT'), 120000)
        return new Promise((resolve, reject) => {
          const request = { resolve, reject }
          waiting = request
          // A send callback may arrive after the next request has reused this worker.
          const failed = () => {
            if (waiting === request) cancel('AI_EXIT')
          }
          try {
            child.postMessage({ kind, data }, (error) => {
              if (error) failed()
            })
          } catch {
            failed()
          }
        })
      },
      directStart(...args) {
        if (audio.active()) throw Error('Сначала верните обычный вывод.')
        return native.start(...args)
      },
      directControl: native.control,
      directStop: (session) => native.stop(session),
      exclusive(rate) {
        if (rate && native.active()) throw Error('Сначала остановите WASAPI Direct.')
        return audio.exclusive(rate)
      },
      pcm: audio.pcm,
    },
  }
}
