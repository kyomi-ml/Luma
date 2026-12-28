import { soundCloudLink } from './soundcloud.mjs'
import { sensitiveText } from './queryPrivacy.mjs'

// Explicit bookmarks only. No account IDs, short links, referrers, titles,
// embeds, descriptions, comments, playback history or catalog cache.
export const maxLinks = 2000
export const maxLinkBytes = 1024 * 1024
const groupMap = new Map([
  ['likes', 'likes'],
  ['favorites', 'likes'],
  ['favourites', 'likes'],
  ['liked_tracks', 'likes'],
  ['reposts', 'reposts'],
  ['repost', 'reposts'],
  ['track-repost', 'reposts'],
  ['playlist-repost', 'reposts'],
  ['artists', 'users'],
  ['users', 'users'],
  ['following', 'users'],
  ['followings', 'users'],
  ['tracks', 'tracks'],
  ['playlists', 'playlists'],
  ['sets', 'playlists'],
])
const nested = ['collection', 'items', 'data', 'links', 'track', 'playlist', 'user', ...groupMap.keys()]

function canonical(value, group) {
  const song = soundCloudLink(value)
  if (!song || song.kind === 'short') return null
  return {
    url: song.url,
    group: song.kind !== 'users' && (group === 'likes' || group === 'reposts') ? group : song.kind,
  }
}

export function listLinks(rows) {
  const keep = new Map()
  if (Array.isArray(rows)) {
    for (const entry of rows.slice(0, maxLinks * 2)) {
      const clean = canonical(entry?.url, entry?.group)
      if (clean && !keep.has(clean.url)) keep.set(clean.url, clean)
      if (keep.size >= maxLinks) break
    }
  }
  return [...keep.values()]
}

export function exportLinks(entries) {
  return JSON.stringify({ links: listLinks(entries) }, null, 2)
}

export function readLinks(text, previous) {
  if (
    typeof text !== 'string' ||
    text.length > maxLinkBytes ||
    new TextEncoder().encode(text).length > maxLinkBytes
  )
    throw Error('limit')
  const seen = new Set(listLinks(previous).map((row) => row.url))
  const result = { links: [], duplicates: 0, overflow: 0 }
  const submit = (value, group) => {
    const row = canonical(value, group)
    if (!row) return
    if (seen.has(row.url)) result.duplicates++
    else if (seen.size === maxLinks) result.overflow++
    else {
      result.links.push(row)
      seen.add(row.url)
    }
  }
  let visited = 0
  function parse(item, category, depth) {
    if (depth > 10 || ++visited > 35000) throw Error('limit')
    if (Array.isArray(item)) {
      for (const row of item) parse(row, category, depth + 1)
      return
    }
    if (typeof item === 'string') return submit(item, category)
    if (
      !item ||
      typeof item !== 'object' ||
      item.private ||
      (item.sharing && item.sharing !== 'public') ||
      item.secret_token ||
      item.private_url ||
      item.secretToken ||
      item.is_private
    )
      return
    const group = groupMap.get(item.group) || groupMap.get(item.type) || category
    const link = item.permalink_url || item.permalinkUrl || item.url || item.href
    if (link && soundCloudLink(link)) return submit(link, group)
    for (const key of nested)
      if (Object.hasOwn(item, key)) parse(item[key], groupMap.get(key) || group, depth + 1)
  }
  const input = text.trim()
  if (/^[\[{]/.test(input)) {
    let json
    try {
      json = JSON.parse(input)
    } catch {
      throw Error('format')
    }
    parse(json, '', 0)
  } else {
    // Do not extract URLs from inside another URL or a parameter. Each
    // permalink must be a complete pasted line or a complete delimited field.
    for (const line of input.split(/[\r\n]+/u)) {
      if (
        line.length > 8192 ||
        /[?&](?:secret|token|password|signature|oauth|access.key)|\b(?:private|secret_token)\b\s*[,;=\t]/i.test(
          line,
        )
      )
        continue
      for (const part of line.split(/[,;\t]/u)) {
        const value = part.trim().replace(/^"([^"]+)"$/u, '$1')
        if (/^(?:https:\/\/)?(?:(?:m|www)\.)?soundcloud\.com\//i.test(value)) submit(value, '')
      }
    }
  }
  return result
}

const normalize = (s) =>
  s
    .toLowerCase()
    .replace(/[-_./]+/gu, ' ')
    .trim()
export function linkInfo(row) {
  const path = row.url.slice('https://soundcloud.com/'.length).split('/')
  return {
    artist: path[0],
    name: path.at(-1),
    kind: path.length === 1 ? 'users' : path.length === 2 ? 'tracks' : 'playlists',
  }
}
const categories = { soundcloudPeople: 'users', soundcloudSearch: 'tracks', soundcloudSets: 'playlists' }
export function matchLinks(entries, query, category = 'all') {
  if (sensitiveText(query) || query.length > 160) return []
  const words = normalize(query).split(/\s+/).slice(0, 12)
  return entries.filter((row) => {
    const { artist, name, kind } = linkInfo(row)
    if (category !== 'all' && (categories[category] ? categories[category] !== kind : row.group !== category))
      return false
    const haystack = normalize(artist + ' ' + name)
    return words.every((word) => haystack.includes(word))
  })
}
