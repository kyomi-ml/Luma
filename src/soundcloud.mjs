import { sensitiveText } from './queryPrivacy.mjs'

// Public SoundCloud permalinks only. Never persist or forward the pasted URL.
const roots = new Set([
  'you',
  'stream',
  'messages',
  'discover',
  'feed',
  'search',
  'settings',
  'groups',
  'charts',
  'stations',
  'upload',
  'mobile',
  'pages',
  'terms-of-use',
  'oauth',
  'connect',
  'signin',
  'logout',
])
const profileTabs = new Set([
  'sets',
  'tracks',
  'reposts',
  'albums',
  'comments',
  'likes',
  'popular-tracks',
  'followers',
  'following',
])
const slug = /^[a-z0-9][a-z0-9_-]{0,199}$/i
const privatePart = /^(?:s-|secret_token)/i

export function soundCloudIntent(input) {
  return typeof input === 'string' && /(?:^|[\s/:@.])soundcloud\.com\b/i.test(input)
}

export function soundCloudSessionMessage(language) {
  return language === 'en'
    ? 'The SoundCloud player disconnected. Open it again to continue.'
    : 'Связь с SoundCloud прервалась. Чтобы продолжить, откройте плеер заново.'
}

export function soundCloudLink(input) {
  if (typeof input !== 'string' || input.length > 2048) return null
  const raw = input.trim()
  if (/[\s\\\u0000-\u001f\u007f]/.test(raw)) return null
  const match = /^(?:https:\/\/)?(?:(www|m|on)\.)?soundcloud\.com\/([^?#]+)(?:[?#].*)?$/i.exec(raw)
  if (!match) return null
  const url = new URL(/^https:\/\//i.test(raw) ? raw : 'https://' + raw)
  if ([...url.searchParams.keys()].some((k) => /secret|token|password|signature|oauth|access.key/i.test(k)))
    return null
  const parts = match[2].replace(/\/$/, '').split('/')
  if (match[1]?.toLowerCase() === 'on') {
    if (parts.length !== 1 || !/^[a-z0-9_-]{5,80}$/i.test(parts[0])) return null
    return { kind: 'short', url: 'https://on.soundcloud.com/' + parts[0] }
  }
  if (!parts.every((s) => slug.test(s)) || roots.has(parts[0].toLowerCase())) return null
  const kind =
    parts.length === 1
      ? 'users'
      : parts.length === 2 && !profileTabs.has(parts[1].toLowerCase())
        ? 'tracks'
        : parts.length === 3 && parts[1] === 'sets'
          ? 'playlists'
          : null
  if (!kind || privatePart.test(parts.at(-1))) return null
  return { kind, url: 'https://soundcloud.com/' + parts.join('/') }
}

export function soundCloudQuery(input) {
  if (typeof input !== 'string') return ''
  const text = input.trim()
  if (
    !text ||
    text.length > 160 ||
    sensitiveText(text) ||
    /[\/\\@:=?#%\u0000-\u001f\u007f]/.test(text) ||
    soundCloudIntent(text)
  )
    return ''
  return text
}

export function soundCloudFrame(result, comments = false) {
  const link = soundCloudLink(result?.url)
  if (
    !link ||
    link.kind === 'short' ||
    link.kind !== result.kind ||
    typeof result.id !== 'string' ||
    !/^[1-9]\d{0,19}$/.test(result.id)
  )
    return ''
  const url = new URL('https://w.soundcloud.com/player/')
  url.searchParams.set('url', 'https://api.soundcloud.com/' + link.kind + '/' + result.id)
  url.searchParams.set('auto_play', 'false')
  url.searchParams.set('color', '#747474')
  url.searchParams.set('show_artwork', 'true')
  url.searchParams.set('show_user', 'true')
  url.searchParams.set('show_comments', String(comments === true))
  url.searchParams.set('download', 'false')
  url.searchParams.set('buying', 'false')
  url.searchParams.set('visual', 'false')
  return url.href
}
