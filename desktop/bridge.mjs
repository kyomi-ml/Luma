import { wasapi } from './wasapi.mjs'
import { direct } from './direct.mjs'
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

export function helpers({ root, send, files = {} }) {
  const audio = wasapi(root, send)
  const native = direct(root, files, send)
  const rpc = presence()
  return {
    stopDirect: native.shutdown,
    cleanup() {
      native.shutdown()
      audio.stop()
      rpc.close()
    },
    actions: {
      presence: rpc.publish,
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
