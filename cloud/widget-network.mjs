import { lookup } from 'node:dns/promises'
import { isIP } from 'node:net'

// A fixed set of official hosts, not a resolver for arbitrary user input.
// Neither a track address, account information nor audio reaches this endpoint.
export const widgetHosts = Object.freeze([
  'w.soundcloud.com',
  'widget.sndcdn.com',
  'api-widget.soundcloud.com',
  'soundcloud.com',
  'on.soundcloud.com',
  'api.soundcloud.com',
  'api-v2.soundcloud.com',
  'a-v2.sndcdn.com',
  'a1.sndcdn.com',
  'i1.sndcdn.com',
  'i2.sndcdn.com',
  'wave.sndcdn.com',
  'cf-media.sndcdn.com',
  'cf-hls-media.sndcdn.com',
  'cf-preview-media.sndcdn.com',
  'cf-hls-opus-media.sndcdn.com',
  'cf-hls-aac-media.sndcdn.com',
])
export function publicIPv4(value) {
  if (typeof value !== 'string' || isIP(value) !== 4) return false
  const [a, b, c] = value.split('.').map(Number)
  return (
    a !== 0 &&
    a !== 10 &&
    a !== 127 &&
    a < 224 &&
    !(a === 100 && b >= 64 && b < 128) &&
    !(a === 169 && b === 254) &&
    !(a === 172 && b >= 16 && b < 32) &&
    !(a === 192 && (b === 168 || (b === 0 && [0, 2].includes(c)) || (b === 88 && c === 99))) &&
    !(a === 198 && (b === 18 || b === 19 || (b === 51 && c === 100))) &&
    !(a === 203 && b === 0 && c === 113)
  )
}
export function addresses(answers) {
  if (!Array.isArray(answers)) return []
  return [...new Set(answers.map((x) => x?.address ?? x).filter(publicIPv4))].slice(0, 6)
}

export async function widgetLookup(resolve, name, signal, timeout = 1600) {
  // A slow system lookup cannot hold the widget open after cancellation.
  signal?.throwIfAborted()
  let timer, cancel
  try {
    return await Promise.race([
      Promise.resolve()
        .then(() => resolve(name, { family: 4, all: true }))
        .then(addresses, () => []),
      new Promise((finish) => {
        cancel = () => finish([])
        timer = setTimeout(cancel, timeout)
        signal?.addEventListener('abort', cancel, { once: true })
      }),
    ])
  } finally {
    clearTimeout(timer)
    if (cancel) signal?.removeEventListener('abort', cancel)
    signal?.throwIfAborted()
  }
}

export function widgetDirectory(resolve = lookup, now = Date.now) {
  let snapshot,
    expires = 0,
    pending
  const lastGood = new Map()
  async function refresh() {
    const results = {}
    const queue = [...widgetHosts]
    const deadline = AbortSignal.timeout(2400)
    async function next() {
      while (queue.length && !deadline.aborted) {
        const name = queue.shift()
        try {
          const ips = await widgetLookup(resolve, name, deadline, 1000)
          if (ips.length) {
            results[name] = ips
            lastGood.set(name, now())
          }
        } catch {
          /* An optional asset host may have no A record. */
        }
      }
    }
    await Promise.all([next(), next(), next()])
    // Retry an outage at most once per 15 s. Preserve each recent good
    // answer for at most three minutes, independently of other hosts.
    expires = now() + (results['w.soundcloud.com'] ? 60000 : 15000)
    if (snapshot)
      for (const host of widgetHosts) {
        if (!results[host] && snapshot[host] && now() - lastGood.get(host) < 180000)
          results[host] = snapshot[host]
      }
    snapshot = results
    return snapshot
  }
  return () => {
    if (snapshot && now() < expires) return Promise.resolve(snapshot)
    return (pending ||= refresh().finally(() => {
      pending = null
    }))
  }
}
