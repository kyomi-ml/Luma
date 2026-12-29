import { createConnection } from 'node:net'
import { randomUUID } from 'node:crypto'
import { mediaCover, mediaLine, mediaText } from '../src/mediaState.mjs'

const field = (value) => [...value].slice(0, 120).join('').padEnd(2, ' ')
const timestamp = (value) => Number.isSafeInteger(value) && value > 0

function label(value) {
  const clean = mediaText(value)
  // Preserve intentional edge spaces for already safe legacy metadata.
  return clean && clean === value.replace(/^ +| +$/g, '') ? value : clean
}

function activity(track) {
  if (!track || track.private || track.titleFromFile) return null
  const title = label(track.title)
  if (!title) return null
  const artist = label(track.artist)
  const line = mediaLine(track.line)
  // Request one bounded public rendition even when an old queue entry
  // points to the full-size original or to a small list thumbnail.
  const cover = mediaCover(track.cover).replace(/[^/]+$/, '400x400')
  const times = {}
  if (timestamp(track.end)) times.end = track.end
  if (timestamp(track.start) && (!times.end || track.start < times.end)) times.start = track.start
  return {
    type: 2,
    details: field(line && artist ? title + ' — ' + artist : title),
    ...(line || artist ? { state: field(line || artist) } : {}),
    ...(line && { status_display_type: 1 }),
    ...(cover && { assets: { large_image: cover, large_text: field(title) } }),
    ...((times.start || times.end) && { timestamps: times }),
  }
}

// A different recording or fewer shared fields must displace the old card
// immediately. Consecutive lyric lines can share one delayed update.
function sameCard(a, b) {
  return a.details === b.details && a.status_display_type === b.status_display_type &&
    (a.status_display_type === 1 || a.state === b.state) &&
    a.assets?.large_image === b.assets?.large_image
}

export function presence(connect = createConnection, { notify, now = () => performance.now() } = {}) {
  let socket, client, pending, desired, sent, inFlight, status
  let deadline, deferred, retry
  let ready = false, failures = 0
  const publications = []

  function report(value) {
    if (!desired || status === value) return
    status = value
    notify?.({ id: client, status: value })
  }

  function settle(result) {
    if (!pending) return
    const request = pending
    pending = null
    if (result === 'error') request.reject(Error('Проверьте Discord и Application ID'))
    else request.resolve(result)
  }

  function disconnect() {
    clearTimeout(deadline)
    clearTimeout(deferred)
    const old = socket
    socket = sent = inFlight = null
    ready = false
    old?.destroy()
  }

  function stopRetry() {
    clearTimeout(retry)
    retry = null
    failures = 0
  }

  function close() {
    stopRetry()
    // Best effort on shutdown. Closing the pipe also releases our own presence.
    if (ready && sent) write(1, command(null))
    disconnect()
    client = desired = status = null
    settle('error')
  }

  // The host may have been asleep beyond the end of the last track. A
  // delayed write must not bring that activity back when Discord starts.
  function expired() {
    const end = desired?.timestamps?.end
    if (!end || end * 1000 > Date.now()) return false
    settle()
    close()
    return true
  }

  function lost(permanent = false) {
    disconnect()
    settle(permanent || !desired ? 'error' : 'retrying')
    if (!desired) return
    if (permanent) {
      report('error')
      desired = null
      return
    }
    report('retrying')
    const wait = Math.min(30000, 1000 * 2 ** Math.min(failures++, 5))
    retry = setTimeout(() => {
      retry = null
      if (desired && !expired()) open()
    }, wait)
    retry.unref?.()
  }

  function write(op, obj) {
    const payload = Buffer.from(JSON.stringify(obj))
    const header = Buffer.alloc(8)
    header.writeUInt32LE(op)
    header.writeUInt32LE(payload.length, 4)
    try {
      socket.write(Buffer.concat([header, payload]))
      return true
    } catch {
      return false
    }
  }

  function command(activity) {
    return { cmd: 'SET_ACTIVITY', args: { pid: process.pid, activity }, nonce: randomUUID() }
  }

  function send(activity) {
    const packet = command(activity)
    sent = activity
    inFlight = packet
    if (activity) publications.push(now())
    clearTimeout(deadline)
    deadline = setTimeout(lost, 4000)
    if (!write(1, packet)) lost()
  }

  function update() {
    clearTimeout(deferred)
    if (!desired) return send(null)
    const time = now()
    // A rolling budget also covers seeks and rapid track switches. Do not
    // retain intermediate lines or make clearing a private track wait.
    while (publications.length && time - publications[0] >= 20050) publications.shift()
    const same = sent && sameCard(sent, desired)
    const after = Math.max(
      publications.length >= 5 ? publications[0] + 20050 : 0,
      same && desired.status_display_type === 1 ? publications.at(-1) + 4050 : 0,
    )
    if (time >= after) return send(desired)
    deferred = setTimeout(() => {
      if (!expired()) update()
    }, Math.ceil(after - time))
    if (sent && !same) send(null)
  }

  function open(index = 0) {
    let pipe, connected = false
    function failed() {
      if (socket !== pipe) return
      if (!connected && desired && index < 9) {
        disconnect()
        open(index + 1)
      } else lost()
    }
    try {
      pipe = connect('\\\\?\\pipe\\discord-ipc-' + index)
    } catch {
      return lost()
    }
    socket = pipe
    deadline = setTimeout(lost, 4000)
    pipe.on('connect', () => {
      connected = true
      if (socket === pipe && !write(0, { v: 1, client_id: client })) lost()
    })
    pipe.on('error', failed)
    pipe.on('close', failed)
    let buffer = Buffer.alloc(0)
    pipe.on('data', (data) => {
      if (socket !== pipe) return
      buffer = Buffer.concat([buffer, data])
      if (buffer.length > 1048576) return lost()
      while (buffer.length >= 8 && socket === pipe) {
        const n = buffer.readUInt32LE(4), op = buffer.readUInt32LE()
        if (n + 8 > 1048576) return lost()
        if (n + 8 > buffer.length) return
        let event
        try {
          event = JSON.parse(buffer.toString('utf8', 8, n + 8))
        } catch {
          return lost()
        }
        buffer = buffer.subarray(8 + n)
        if (!event || op === 2) return lost(event?.code === 4000)
        if (op === 3) {
          if (!write(4, event)) return lost()
          continue
        }
        if (op !== 1 || (event.nonce && event.nonce !== inFlight?.nonce)) continue
        if (event.evt === 'ERROR') return lost(true)
        if (event.evt === 'READY' && !ready) {
          ready = true
          clearTimeout(deadline)
          update()
        }
        if (event.cmd === 'SET_ACTIVITY' && ready && inFlight) {
          clearTimeout(deadline)
          inFlight = null
          failures = 0
          // An old ACK cannot acknowledge a still queued line or a clear.
          if (sent === desired) {
            report('connected')
            settle()
          }
        }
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
      // Only the latest sanitized snapshot survives a lost connection. Never
      // keep an IPC request outstanding while backing off or when disabled.
      desired = activity(track)
      settle()
      if (!desired) {
        status = null
        stopRetry()
        if (!socket) return
      }
      if (retry) return 'retrying'
      const answer = new Promise((resolve, reject) => {
        pending = { resolve, reject }
      })
      if (ready) update()
      else if (!socket) open()
      return answer
    },
  }
}
