// Accept only complete public playlist paths understood by the desktop service.
// Discard tracking and share parameters. Never pass a pasted URL to the host.
export function parseYandexPlaylistLink(value) {
  if (typeof value !== 'string' || value.length > 2048) return null
  const match =
    /^https:\/\/(music\.yandex\.(?:ru|com|by|kz))\/(?:users\/(\d{1,18})\/playlists\/(\d{1,18})|playlists\/(\d{1,18}):(\d{1,18}))\/?(?:[?#][^\s\\]*)?$/i.exec(
      value.trim(),
    )
  if (!match) return null
  const uid = match[2] || match[4]
  const id = match[3] || match[5]
  if (!Number(uid) || !Number(id)) return null
  return { uid, id, url: 'https://' + match[1].toLowerCase() + '/users/' + uid + '/playlists/' + id }
}
