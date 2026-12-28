export const sources = {
  spotify: 'Spotify',
  apple: 'Apple Music / iTunes',
  youtube: 'YouTube Music',
  vk: 'VK',
  yandex: '',
  soundcloud: 'SoundCloud',
  generic: '',
}

// This is an offline hint for the transfer assistant. Only the name of the
// source crosses the view boundary. Never store or follow an invitation URL.
export function playlistFileSource(value) {
  if (typeof value !== 'string' || value.length > 2048) return
  const text = value.trim()
  if (!/^https:\/\/[a-z0-9.-]+\//i.test(text) || /[\s\\\p{C}]/u.test(text)) return
  let url
  try {
    url = new URL(text)
  } catch {
    return
  }
  const { hostname, pathname: path } = url
  if (hostname === 'open.spotify.com' && /^\/(?:intl-[a-z]{2}\/)?playlist\/[a-z0-9]+\/?$/i.test(path)) return 'spotify'
  if (hostname === 'music.apple.com' && /^\/(?:[a-z]{2}\/)?playlist\/(?:[^/]+\/)?pl[.-][a-z0-9_-]+\/?$/i.test(path)) return 'apple'
  if (/^(?:(?:www|music|m)\.)?youtube\.com$/.test(hostname) &&
    /^\/(?:playlist|watch)\/?$/.test(path) && /^[a-z0-9_-]+$/i.test(url.searchParams.get('list') || '')) return 'youtube'
  if (/^(?:m\.)?vk\.(?:com|ru)$/.test(hostname) &&
    /^\/(?:music\/playlist\/|audio_playlist)-?\d+_\d+(?:_[a-z0-9_-]+)?\/?$/i.test(path)) return 'vk'
  if (/^music\.yandex\.(?:ru|com|by|kz)$/.test(hostname) &&
    /^\/(?:users\/[^/]+\/playlists\/\d+|playlists\/[a-z0-9-]+)\/?$/i.test(path)) return 'yandex'
  if (/^(?:(?:www|m)\.)?soundcloud\.com$/.test(hostname) &&
    /^\/[a-z0-9_-]+\/sets\/[a-z0-9_-]+\/?$/i.test(path)) return 'soundcloud'
}
