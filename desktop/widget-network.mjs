import { once } from 'node:events'
import { lookup } from 'node:dns/promises'
import { createServer } from 'node:http'
import { request as httpsRequest } from 'node:https'
import { connect as openSocket, isIPv4 } from 'node:net'
import { connect as openTls } from 'node:tls'
import { Readable } from 'node:stream'
import { addresses, widgetHosts, widgetLookup } from '../cloud/widget-network.mjs'

const routesUrl = 'https://music.yukihoshi.online/api/v1/soundcloud/routes'
const certificate = /CERT|SELF_SIGNED|VERIFY|HOSTNAME/i
const blocked = new Error('Widget route is closed')
const isCertificate = (error) => certificate.test(error?.code || error?.cause?.code || '')
const remote = (host) => widgetHosts.includes(host)
const publicUrl = (u, method) =>
  u.protocol === 'https:' &&
  !u.port &&
  !u.username &&
  !u.password &&
  ((u.hostname === 'on.soundcloud.com' && method === 'HEAD') ||
    (u.hostname === 'soundcloud.com' && u.pathname === '/oembed' && (!method || method === 'GET')))

export async function widgetDirectoryRequest(signal, fetchImpl = fetch) {
  const response = await fetchImpl(routesUrl, {
    signal: AbortSignal.any([signal, AbortSignal.timeout(3200)]),
    redirect: 'error',
    credentials: 'omit',
  })
  if (
    !response.ok ||
    !response.body ||
    !/^application\/json\b/i.test(response.headers.get('content-type') || '')
  ) {
    await response.body?.cancel()
    throw blocked
  }
  const bytes = []
  let length = 0
  for await (const chunk of response.body) {
    if ((length += chunk.length) > 8192) throw blocked
    bytes.push(chunk)
  }
  const data = JSON.parse(Buffer.concat(bytes).toString('utf8'))
  return Object.fromEntries(widgetHosts.map((host) => [host, addresses(data?.[host])]))
}

// Test a candidate using the original DNS name for SNI and certificate checks.
// No application data is sent until the actual WebView establishes its own TLS.
function verify(host, address, signal) {
  return new Promise((resolve, reject) => {
    const socket = openTls({
      host: address,
      servername: host,
      port: 443,
      rejectUnauthorized: true,
      signal: AbortSignal.any([signal, AbortSignal.timeout(2450)]),
    })
    socket.once('error', reject)
    socket.once('secureConnect', () => {
      if (socket.authorized) resolve(address)
      else reject(blocked)
      socket.destroy()
    })
  })
}

export function createWidgetRoutes({
  resolve = lookup,
  probe = verify,
  directory = widgetDirectoryRequest,
  now = Date.now,
} = {}) {
  const cache = new Map(),
    pending = new Map(),
    failures = new Map(),
    fetching = new Map()
  let snapshot,
    previous = 0
  function remoteAddresses(signal) {
    signal.throwIfAborted()
    if (snapshot && now() - previous < 60000) return Promise.resolve(snapshot)
    // Share the directory within a check or widget, never its cancellation
    // with an unrelated session. A late reply must not replace a fresh cache.
    if (fetching.has(signal)) return fetching.get(signal)
    const work = directory(signal)
      .then((result) => {
        signal.throwIfAborted()
        snapshot = result
        previous = now()
        return result
      })
      .finally(() => fetching.delete(signal))
    fetching.set(signal, work)
    return work
  }
  async function race(host, candidates, signal) {
    // Limit simultaneous TCP handshakes per hostname. Cancel the losers
    // immediately and preserve certificate failures as hard failures.
    for (let at = 0; at < candidates.length; at += 3) {
      const stop = new AbortController()
      const current = AbortSignal.any([stop.signal, signal])
      try {
        return await Promise.any(candidates.slice(at, at + 3).map((ip) => probe(host, ip, current)))
      } catch (e) {
        signal.throwIfAborted()
        const bad = e.errors?.find(isCertificate)
        if (bad) throw bad
      } finally {
        stop.abort()
      }
    }
    return null
  }
  async function locate(host, signal, assistance) {
    // Some local network stacks give a synthetic address for a public host.
    // Only the OS lookup can supply it. The public directory cannot opt into
    // this path. The probe verifies the original site's TLS identity first.
    let local = []
    const own = await widgetLookup(
      async (name, options) => {
        const result = await resolve(name, options)
        if (Array.isArray(result))
          local = result
            .map((r) => r?.address ?? r)
            .filter((ip) => typeof ip === 'string' && isIPv4(ip) && /^198\.(?:18|19)\./.test(ip))
            .slice(0, 3)
        return result
      },
      host,
      signal,
    )
    if (!own.length) own.push(...local)
    const recent = failures.get(host)
    const preferred = (ip) => !recent || now() >= recent.until || ip !== recent.address
    const primary = own.filter(preferred)
    const direct = await race(host, primary.length ? primary : own, signal)
    if (direct) return { address: direct, assisted: false }
    if (!assistance) throw blocked
    const list = await remoteAddresses(signal)
    signal.throwIfAborted()
    const published = addresses(list[host])
    const alternatives = published.filter((ip) => !own.includes(ip) && preferred(ip))
    if (!alternatives.length) alternatives.push(...published.filter(preferred).slice(0, 3))
    if (!alternatives.length) alternatives.push(...published.slice(0, 1))
    const found = await race(host, alternatives, signal)
    if (!found) throw blocked
    return { address: found, assisted: true }
  }
  function address(host, signal, assistance) {
    signal.throwIfAborted()
    if (!remote(host)) throw blocked
    const key = String(!!assistance) + ':' + host
    const known = cache.get(key)
    if (known && known.expires > now()) return Promise.resolve(known.result)
    const running = pending.get(key)
    if (running?.signal === signal) return running.work
    const work = locate(host, signal, assistance)
      .then((result) => {
        signal.throwIfAborted()
        cache.set(key, { result, expires: now() + 45000 })
        return result
      })
      .finally(() => {
        if (pending.get(key)?.work === work) pending.delete(key)
      })
    pending.set(key, { work, signal })
    return work
  }
  function forget(host, ip) {
    if (!remote(host)) return
    if (ip) failures.set(host, { address: ip, until: now() + 20000 })
    for (const mode of [true, false]) {
      const key = mode + ':' + host
      if (!ip || cache.get(key)?.result.address === ip) cache.delete(key)
    }
  }
  return { address, forget }
}

// A replacement fetch for the two public metadata operations. It cannot
// follow redirects, forward credentials, or request audio.
function getMetadata(url, address, init) {
  return new Promise((resolve, reject) => {
    const req = httpsRequest(
      url,
      {
        method: init.method || 'GET',
        agent: false,
        rejectUnauthorized: true,
        signal: init.signal,
        lookup: (_name, options, done) => done(null, options.all ? [{ address, family: 4 }] : address, 4),
        headers: { Accept: 'application/json', 'Accept-Encoding': 'identity' },
      },
      (reply) => {
        const status = reply.statusCode
        const empty = init.method === 'HEAD' || [204, 205, 304].includes(status)
        if (empty) reply.resume()
        try {
          resolve(new Response(empty ? null : Readable.toWeb(reply), { status, headers: reply.headers }))
        } catch (e) {
          reply.destroy()
          reject(e)
        }
      },
    )
    req.on('error', reject)
    req.end()
  })
}

export function widgetNetwork(
  port,
  { routes = createWidgetRoutes(), direct = fetch, metadata = getMetadata, connect = openSocket } = {},
) {
  let session,
    health,
    server,
    available = false
  const connections = new Set()
  function end(ticket) {
    // Full shutdown (including logout) also cancels a standalone check.
    // A delayed close for one widget must not cancel a newer diagnostic.
    if (ticket === undefined) stopCheck()
    if (!session || (ticket !== undefined && ticket !== session.ticket)) return
    session.controller.abort()
    for (const pair of connections) pair.close()
    session = null
  }
  function begin(ticket, assistance) {
    end()
    const controller = new AbortController()
    session = { ticket, assistance: assistance === true, controller, assisted: false }
    const watchdog = setTimeout(() => end(ticket), 180000)
    watchdog.unref()
    session.watchdog = watchdog
    controller.signal.addEventListener('abort', () => clearTimeout(watchdog), { once: true })
  }
  function heartbeat(ticket) {
    if (!session || ticket !== session.ticket) return false
    session.watchdog.refresh()
    return { assisted: session.assisted, available }
  }
  async function request(input, init) {
    const url = new URL(input)
    if (!session || !publicUrl(url, init.method)) throw blocked
    const current = session
    const signal = AbortSignal.any([init.signal, current.controller.signal])
    try {
      return await direct(input, { ...init, signal: AbortSignal.any([signal, AbortSignal.timeout(3700)]) })
    } catch (e) {
      signal.throwIfAborted()
      if (isCertificate(e) || !current.assistance) throw e
      for (let attempt = 0; attempt < 2; attempt++) {
        const route = await routes.address(url.hostname, signal, true)
        signal.throwIfAborted()
        current.assisted ||= route.assisted
        try {
          return await metadata(url, route.address, {
            ...init,
            signal: AbortSignal.any([signal, AbortSignal.timeout(4800)]),
          })
        } catch (error) {
          signal.throwIfAborted()
          routes.forget(url.hostname, route.address)
          if (isCertificate(error) || attempt) throw error
        }
      }
    }
  }
  // HTTP CONNECT is accepted on loopback only while an approved widget is
  // open. TLS remains end to end, including media, consent and access decisions.
  async function onConnect(req, socket, head) {
    const target = /^([a-z0-9.-]+):443$/.exec(req.url)?.[1]
    if (
      !session ||
      !remote(target) ||
      socket.remoteAddress !== '127.0.0.1' ||
      req.headers.host !== req.url ||
      head.length ||
      connections.size >= 24
    ) {
      socket.on('error', () => {})
      socket.end('HTTP/1.1 403 Forbidden\r\nConnection: close\r\nContent-Length: 0\r\n\r\n')
      return
    }
    const current = session
    let upstream,
      closed = false
    const pair = {
      close() {
        if (closed) return
        closed = true
        connections.delete(pair)
        socket.destroy()
        upstream?.destroy()
      },
    }
    connections.add(pair)
    socket.on('error', pair.close).on('close', pair.close).setTimeout(12000, pair.close)
    for (let attempt = 0; attempt < 2; attempt++) {
      let route
      try {
        route = await routes.address(target, current.controller.signal, current.assistance)
        if (closed || current !== session) return pair.close()
        current.assisted ||= route.assisted
        upstream = connect({ host: route.address, port: 443, family: 4 })
        await once(upstream, 'connect', {
          signal: AbortSignal.any([current.controller.signal, AbortSignal.timeout(2400)]),
        })
        if (closed || current !== session) return pair.close()
      } catch {
        upstream?.destroy()
        if (!route || closed || current !== session) return pair.close()
        routes.forget(target, route.address)
        if (attempt) return pair.close()
        continue
      }
      // Only retry before acknowledging CONNECT. Never replay a TLS stream.
      // An immediate reset is a reason to choose another IP next time.
      const disconnected = () => {
        if (!closed && upstream.bytesRead === 0) routes.forget(target, route.address)
        pair.close()
      }
      upstream.once('error', disconnected).once('close', disconnected)
      socket.setTimeout(90000)
      socket.write('HTTP/1.1 200 Connection Established\r\n\r\n')
      socket.pipe(upstream)
      upstream.pipe(socket)
      return
    }
  }
  if (Number.isInteger(port) && port > 1023 && port <= 65535) {
    server = createServer({ requestTimeout: 7000, headersTimeout: 5000, maxHeaderSize: 4096 }, (_, res) => {
      res.writeHead(403, { Connection: 'close' })
      res.end()
    })
    server.maxConnections = 36
    server.on('connect', onConnect)
    server.on('error', () => {
      available = false
    })
    server.listen(port, '127.0.0.1', () => {
      available = true
    })
    server.unref()
  }
  function stopCheck() {
    const active = health
    health = null
    active?.controller.abort()
  }
  function cancelCheck(ticket) {
    if (!ticket || ticket !== health?.ticket) return false
    stopCheck()
    return true
  }
  function check(assistance, ticket) {
    const enabled = assistance === true
    if (health?.enabled === enabled && health.ticket === ticket) return health.work
    stopCheck()
    const controller = new AbortController()
    const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(10500)])
    const active = { controller, enabled, ticket }
    health = active
    active.work = Promise.all(
      // Check the hosts that bootstrap the actual frame, including its
      // separate metadata API and script CDN. The library URL alone may work
      // while the player itself is unable to render.
      ['soundcloud.com', 'w.soundcloud.com', 'api-widget.soundcloud.com', 'widget.sndcdn.com'].map(async (name) => {
        try {
          const route = await routes.address(name, signal, enabled)
          return route.assisted ? 'backup' : 'direct'
        } catch {
          return 'unavailable'
        }
      }),
    )
      .then(([metadata, player, api, assets]) =>
        controller.signal.aborted ? false : { metadata, player, api, assets, available },
      )
      .finally(() => {
        if (health === active) health = null
      })
    return active.work
  }
  return {
    begin,
    end,
    heartbeat,
    request,
    check,
    cancelCheck,
    close() {
      end()
      server?.close()
    },
  }
}
