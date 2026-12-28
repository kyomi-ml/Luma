import { randomBytes } from 'node:crypto'
import { createServer } from 'node:http'
import { filenameTitle, mediaText } from '../src/mediaState.mjs'

// Entirely local browser source. Metadata is never interpolated into markup,
// CSS, a URL or script. A disconnected player fades out even if OBS stays open.
function overlay(nonce) {
  return (
    '<!doctype html><html lang="en"><meta charset="utf-8">' +
    '<meta name="viewport" content="width=device-width,initial-scale=1"><title>noctlume</title>' +
    '<style nonce="' +
    nonce +
    '">' +
    'body{margin:0;color:white;font:16px/1.35 "Segoe UI",sans-serif}' +
    'main{width:min(410px,100%);box-sizing:border-box;padding:16px 21px;border-radius:22px;' +
    'background:linear-gradient(135deg,#333d,#0c0c0dd9);border:1px solid #fff3}' +
    'strong,span{display:block;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}' +
    'strong{font-size:21px;font-weight:600}span{opacity:.79}' +
    'progress{appearance:none;display:block;width:100%;height:4px;margin-top:12px}' +
    'progress::-webkit-progress-bar{background:#fff3;border-radius:4px}' +
    'progress::-webkit-progress-value{background:#eee;border-radius:4px}' +
    '[hidden]{display:none}</style><main hidden><strong></strong><span></span><progress></progress></main>' +
    '<script nonce="' +
    nonce +
    '">' +
    'const box=document.querySelector("main"),[title,artist,line]=box.children;' +
    'function render(song){box.hidden=song?.status!=="playing";' +
    'title.textContent=song?.title||"";artist.textContent=song?.artist||"";' +
    'line.hidden=!song?.duration;line.max=song?.duration||1;line.value=song?.position||0}' +
    'async function tick(){try{const reply=await fetch("now.json",{cache:"no-store",redirect:"error",credentials:"omit",signal:AbortSignal.timeout(2000)});' +
    'render(reply.ok?await reply.json():null)}catch{render(null)}setTimeout(tick,1000)}tick()' +
    '</script></html>'
  )
}

function publicTrack(state, now) {
  if (state?.status !== 'playing' || state.private || filenameTitle(state)) return null
  const title = mediaText(state.title)
  if (!title) return null
  const duration = Number.isFinite(state.duration) && state.duration > 0 ? state.duration : 0
  const position = Number.isFinite(state.position) && state.position > 0 ? state.position : 0
  const rate = Number.isFinite(state.rate) && state.rate > 0 && state.rate <= 8 ? state.rate : 1
  return { title, artist: mediaText(state.artist), position, duration, rate, at: now }
}

function snapshot(track, now) {
  if (!track || now < track.at || now - track.at > 15000) return { status: 'stopped' }
  const { title, artist, duration, position, rate } = track
  const seconds = position + ((now - track.at) / 1000) * rate
  if (duration && seconds >= duration) return { status: 'stopped' }
  return { status: 'playing', title, artist, duration, position: Math.floor(seconds * 1000) / 1000 }
}

export function obsSource(clock = Date.now) {
  let live
  function stop(session) {
    if (!live || (session != null && session !== live.session)) return false
    const closed = live
    live = null
    closed.track = null
    closed.cancel?.()
    closed.server.close()
    closed.server.closeAllConnections()
    return true
  }
  async function start(session) {
    if (typeof session !== 'string' || !/^[0-9a-f-]{36}$/i.test(session)) throw Error('Проверьте сеанс OBS')
    stop()
    const key = '/' + randomBytes(32).toString('base64url') + '/'
    const nonce = randomBytes(18).toString('base64url')
    const source = overlay(nonce)
    const context = { session, sequence: -1 }
    const server = createServer({ headersTimeout: 5000, requestTimeout: 5000 }, (req, res) => {
      res.setHeader('Cache-Control', 'no-store')
      res.setHeader('Referrer-Policy', 'no-referrer')
      res.setHeader('X-Content-Type-Options', 'nosniff')
      res.setHeader('Cross-Origin-Resource-Policy', 'same-origin')
      res.setHeader(
        'Content-Security-Policy',
        "default-src 'none'; script-src 'nonce-" +
          nonce +
          "'; style-src 'nonce-" +
          nonce +
          "'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'",
      )
      const { host, origin } = req.headers
      const site = req.headers['sec-fetch-site']
      if (
        live !== context ||
        !context.host ||
        req.socket.remoteAddress !== '127.0.0.1' ||
        host !== context.host ||
        (origin !== undefined && origin !== 'http://' + host) ||
        (site !== undefined && site !== 'none' && site !== 'same-origin')
      )
        return res.writeHead(403).end()
      if (req.method !== 'GET') return res.writeHead(405, { Allow: 'GET' }).end()
      if (req.url === key)
        return res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' }).end(source)
      if (req.url === key + 'now.json')
        return res
          .writeHead(200, { 'Content-Type': 'application/json' })
          .end(JSON.stringify(snapshot(context.track, clock())))
      res.writeHead(404).end()
    })
    context.server = server
    live = context
    server.maxConnections = 12
    server.keepAliveTimeout = 2400
    server.on('error', () => {
      if (live === context) stop(session)
    })
    return new Promise((resolve, reject) => {
      context.cancel = () => reject(Error('Не удалось запустить источник OBS'))
      server.listen(0, '127.0.0.1', () => {
        // A logout or second start can precede the asynchronous bind.
        if (live !== context) return server.close()
        context.cancel = null
        context.host = '127.0.0.1:' + server.address().port
        const url = 'http://' + context.host + key
        resolve({ url, json: url + 'now.json' })
      })
    })
  }
  function update(session, sequence, state) {
    if (!live || session !== live.session) return false
    if (Number.isSafeInteger(sequence) && sequence > live.sequence) {
      live.sequence = sequence
      live.track = publicTrack(state, clock())
    }
    return true
  }
  return { start, update, stop }
}
