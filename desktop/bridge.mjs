import { wasapi } from './wasapi.mjs'
import { direct } from './direct.mjs'
import { createConnection } from 'node:net'
import { randomUUID } from 'node:crypto'
import { mediaCover, mediaText } from '../src/mediaState.mjs'

function activity(track) {
  if (!track || track.private || track.titleFromFile) return null
  const field = (value) => {
    const text = mediaText(value)
    if (!text) return undefined
    const display = text === value.replace(/^ +| +$/g, '') ? value : text
    return [...display].slice(0, 120).join('').padEnd(2, ' ')
  }
  const details = field(track.title)
  if (!details) return null
  const state = field(track.artist)
  const cover = mediaCover(track.cover)
  return {
    type: 2,
    details,
    ...(state && { state }),
    ...(cover && { assets: { large_image: cover } }),
    ...(Number.isSafeInteger(track.end) && track.end > 0 && { timestamps: { end: track.end } }),
  }
}

export function presence(connect = createConnection) {
  let socket, client, pending
  let ready = false
  function settle(failed = false) {
    if (!pending) return
    const result = pending
    pending = null
    clearTimeout(result.timeout)
    if (failed) result.reject(Error('Проверьте Discord и Application ID'))
    else result.resolve()
  }
  function close() {
    const old = socket
    socket = client = null
    ready = false
    settle(true)
    old?.destroy()
  }
  function send(op, obj) {
    const payload = Buffer.from(JSON.stringify(obj))
    const header = Buffer.alloc(8)
    header.writeUInt32LE(op)
    header.writeUInt32LE(payload.length, 4)
    try {
      socket.write(Buffer.concat([header, payload]))
    } catch {
      close()
    }
  }
  function update() {
    if (!pending) return
    const { activity, nonce } = pending
    send(1, { cmd: 'SET_ACTIVITY', args: { pid: process.pid, activity }, nonce })
  }
  function open(id) {
    let buffer = Buffer.alloc(0)
    const pipe = connect('\\\\?\\pipe\\discord-ipc-0')
    socket = pipe
    pipe.on('connect', () => {
      if (socket === pipe) send(0, { v: 1, client_id: id })
    })
    pipe.on('error', () => {
      if (pipe === socket) close()
    })
    pipe.on('close', () => {
      if (pipe === socket) close()
    })
    pipe.on('data', (data) => {
      if (socket !== pipe) return
      buffer = Buffer.concat([buffer, data])
      if (buffer.length > 1048576) return close()
      while (buffer.length >= 8 && socket === pipe) {
        const n = buffer.readUInt32LE(4),
          op = buffer.readUInt32LE()
        if (n + 8 > 1048576) return close()
        if (n + 8 > buffer.length) return
        let event
        try {
          event = JSON.parse(buffer.toString('utf8', 8, n + 8))
        } catch {
          return close()
        }
        buffer = buffer.subarray(8 + n)
        if (!event || op === 2) return close()
        if (op === 3) {
          send(4, event)
          continue
        }
        // A delayed acknowledgement for the old recording must not confirm
        // or disconnect a new one after a seek or a privacy change.
        if (event.nonce && event.nonce !== pending?.nonce) continue
        if (event.evt === 'ERROR') return close()
        if (event.evt === 'READY') {
          ready = true
          update()
        }
        if (event.cmd === 'SET_ACTIVITY' && ready) settle()
      }
    })
  }
  return {
    close,
    async publish(id, track) {
      if (!id) return close()
      if (id !== client) close()
      if (typeof id !== 'string' || !/^\d{17,20}$/.test(id)) throw Error('Проверьте Application ID Discord')
      client = id
      const next = activity(track)
      if (!socket && !next) return
      // Only the newest request can remain outstanding, including during
      // the handshake. The UI discards completions for superseded requests.
      settle()
      const answer = new Promise((resolve, reject) => {
        pending = { resolve, reject, activity: next, nonce: randomUUID(), timeout: setTimeout(close, 4000) }
      })
      try {
        if (ready) update()
        else if (!socket) open(id)
      } catch {
        close()
      }
      return answer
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
