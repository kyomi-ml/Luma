import { soundCloudLink } from '../src/soundcloud.mjs'
import { widgetNetwork } from './widget-network.mjs'

// We use the public oEmbed endpoint strictly for its canonical widget target.
// Its returned HTML, cover URLs, scripts and account data never reach the WebView.
const options = { credentials: 'omit', redirect: 'manual', referrerPolicy: 'no-referrer' }
const limit = 64 * 1024
async function metadata(response) {
  if (
    !/^application\/json(?:\s*;|$)/i.test(response.headers.get('content-type') || '') ||
    Number(response.headers.get('content-length')) > limit ||
    !response.body
  ) {
    await response.body?.cancel()
    return null
  }
  const bytes = []
  let length = 0
  for await (const chunk of response.body) {
    if ((length += chunk.length) > limit) return null
    bytes.push(chunk)
  }
  const data = JSON.parse(Buffer.concat(bytes).toString('utf8'))
  return typeof data?.html === 'string' ? data.html : null
}

export function publicEmbedId(html, kind) {
  if (typeof html !== 'string') return null
  const source = /<iframe\b[^>]*?\ssrc\s*=\s*["'](https:\/\/w\.soundcloud\.com\/player\/\?[^"']+)["']/i.exec(
    html,
  )?.[1]
  if (!source) return null
  const url = new URL(source.replaceAll('&amp;', '&')).searchParams.get('url')
  const target = /^https?:\/\/api\.soundcloud\.com\/(tracks|playlists|users)\/([1-9]\d{0,19})\/?$/.exec(
    url || '',
  )
  return target?.[1] === kind ? target[2] : null
}

export function soundCloudActions(request = globalThis.fetch, deadline = 10000) {
  let active
  function soundcloudCancel(ticket) {
    if (active && active.ticket === ticket) {
      active.controller.abort()
      active = null
    }
  }
  async function soundcloud(input, ticket) {
    let link = soundCloudLink(input)
    if (!link || typeof ticket !== 'string' || !/^[a-f0-9-]{36}$/i.test(ticket)) return { error: 'invalid' }
    active?.controller.abort()
    const controller = new AbortController()
    active = { ticket, controller }
    const timer = setTimeout(() => controller.abort(), deadline)
    const init = { ...options, signal: controller.signal }
    try {
      if (link.kind === 'short') {
        // Read a single redirect without following it. Never request the destination.
        const redirect = await request(link.url, { ...init, method: 'HEAD' })
        await redirect.body?.cancel()
        if (redirect.status === 429) return { error: 'busy' }
        if (![301, 302, 303, 307, 308].includes(redirect.status)) return { error: 'short' }
        link = soundCloudLink(redirect.headers.get('location'))
        if (!link || link.kind === 'short') return { error: 'short' }
      }
      controller.signal.throwIfAborted()
      const endpoint = new URL('https://soundcloud.com/oembed')
      endpoint.search = new URLSearchParams({ format: 'json', url: link.url })
      const response = await request(endpoint.href, { ...init, headers: { Accept: 'application/json' } })
      if (response.status !== 200) {
        await response.body?.cancel()
        const error = response.status === 429 ? 'busy' : response.status >= 500 ? 'network' : 'unavailable'
        return { error }
      }
      const id = publicEmbedId(await metadata(response), link.kind)
      controller.signal.throwIfAborted()
      return id ? { ...link, id } : { error: 'unavailable' }
    } catch {
      return { error: 'network' }
    } finally {
      clearTimeout(timer)
      if (active?.controller === controller) active = null
    }
  }
  return { soundcloud, soundcloudCancel }
}

export function widgetService(port, network = widgetNetwork(port)) {
  const actions = soundCloudActions(network.request, 18500)
  let latest
  function cancel(ticket) {
    if (!ticket || ticket !== latest) return
    latest = null
    actions.soundcloudCancel(ticket)
    network.end(ticket)
  }
  return {
    close: () => {
      cancel(latest)
      network.close()
    },
    end() {
      cancel(latest)
      network.end()
    },
    actions: {
      soundcloudCancel: cancel,
      soundcloudClose: cancel,
      soundcloudStatus: network.heartbeat,
      soundcloudCheck: network.check,
      soundcloudCancelCheck: network.cancelCheck,
      async soundcloud(input, ticket, assistance = true) {
        if (!soundCloudLink(input) || typeof ticket !== 'string' || !/^[a-f0-9-]{36}$/i.test(ticket))
          return { error: 'invalid' }
        cancel(latest)
        latest = ticket
        network.begin(ticket, assistance)
        const answer = await actions.soundcloud(input, ticket)
        if (latest !== ticket) return { error: 'network' }
        if (answer.error) cancel(ticket)
        return answer
      },
    },
  }
}
