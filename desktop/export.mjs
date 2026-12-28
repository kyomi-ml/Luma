import { openAsBlob } from 'node:fs'
import { createHash } from 'node:crypto'
import { extname } from 'node:path'
import { lstat } from 'node:fs/promises'

const supported = /^\.(mp3|wav|flac|ogg|m4a|opus|aac|webm)$/i
const numeric = /^\d{1,18}$/
export const stamp = (path, info) =>
  createHash('sha256')
    .update(JSON.stringify([path, info.dev, info.ino, info.size, info.mtimeMs, info.ctimeMs]))
    .digest('hex')

export async function catalogPreview(client, items, files, context) {
  if (!client?.accountUid || String(client.accountUid) !== context?.uid || !Array.isArray(context.keys))
    throw Error('Для экспорта войдите в Яндекс и выберите свои записи')
  if (!Array.isArray(items) || !items.length || items.length > 50_000)
    throw Error('Выберите плейлист до 50 000 записей')
  const owned = new Set(context.keys)
  const ready = [],
    local = [],
    excluded = {},
    stamps = {}
  let bytes = 0
  const seen = new Map()
  async function classify(item, index) {
    if (!item || item.unavailable) return 'unavailable'
    if (item.external || item.audio || String(item.file || '').startsWith('cloud-')) return 'external'
    if (!item.file)
      return numeric.test(String(item.id)) && numeric.test(String(item.albumId)) ? 'catalog' : 'invalid'
    if (typeof item.file !== 'string' || !owned.has(item.file)) return 'owner'
    if (!Object.hasOwn(files, item.file)) return 'missing'
    const path = files[item.file]
    if (!supported.test(extname(path))) return 'format'
    if (!seen.has(path))
      seen.set(
        path,
        lstat(path).catch(() => null),
      )
    const entry = await seen.get(path)
    if (!entry?.isFile()) return 'missing'
    if (entry.size <= 0 || entry.size > 1024 ** 3) return 'format'
    stamps[index] = stamp(path, entry)
    bytes += entry.size
    return 'local'
  }
  for (let i = 0; i < items.length; i += 8) {
    const group = await Promise.all(items.slice(i, i + 8).map((item, offset) => classify(item, i + offset)))
    group.forEach((value, k) => {
      if (value === 'catalog') ready.push(i + k)
      else if (value === 'local') local.push(i + k)
      else excluded[value] = (excluded[value] || 0) + 1
    })
  }
  return { ready, local, bytes, excluded, stamps }
}

export async function uploadAudio(client, kind, item, files, current, hooks = {}) {
  const path = files[item.file]
  const ext = extname(path)
  const info = await lstat(path)
  if (!supported.test(ext) || !info.isFile() || item.stamp !== stamp(path, info)) throw Error('Файл потерян')
  const blob = await openAsBlob(path)
  const uid = client.accountUid
  const name =
    [item.artist, item.title]
      .filter(Boolean)
      .join(' - ')
      .replace(/[\\/:*?"<>|]/g, ' ')
      .slice(0, 120) + ext
  const params = new URLSearchParams({ uid, 'playlist-id': uid + ':' + kind, path: name })
  if (!current()) throw Error('Профиль изменился')
  const target = await client.request.post(client.baseUrl + '/loader/upload-url?' + params)
  if (!target?.['ugc-track-id'] || !target['post-target']) throw Error('Яндекс отклонил загрузку файла')
  const url = new URL(target['post-target'])
  if (
    !current() ||
    files[item.file] !== path ||
    url.username ||
    url.password ||
    url.port ||
    url.protocol !== 'https:' ||
    !/\.(yandex\.(ru|net|com)|yandexcloud\.net)$/.test(url.hostname)
  )
    throw Error('Неподдерживаемый адрес загрузки')
  const body = new FormData()
  body.append('file', blob, name)
  const id = String(target['ugc-track-id'])
  hooks.sending?.(id)
  const timeout = AbortSignal.timeout(120000)
  const res = await fetch(url, {
    method: 'POST',
    body,
    signal: hooks.signal ? AbortSignal.any([hooks.signal, timeout]) : timeout,
    redirect: 'error',
  })
  if (!res.ok) throw Error('Яндекс не принял аудиофайл')
  hooks.accepted?.(id)
  if (!current()) throw Error('Профиль изменился')
  await client.request
    .post(
      client.baseUrl + '/ugc/tracks/' + encodeURIComponent(id) + '/change',
      JSON.stringify({ title: item.title, artist: item.artist }),
    )
    .catch(() => {})
  return { id }
}
export async function exportPlaylist(client, title, items, files, send, context, current) {
  const plan = await catalogPreview(client, items, files, context)
  if (
    !current() ||
    plan.ready.length + plan.local.length !== items.length ||
    plan.local.some((index) => items[index].stamp !== plan.stamps[index])
  )
    throw Error('Список записей изменился. Откройте экспорт заново.')
  const p = await client.usersPlaylistsCreate(title.slice(0, 100), 'private')
  if (!p) throw Error('Плейлист не создан')
  const rows = []
  let skipped = 0
  try {
    for (const item of items) {
      if (!current()) throw Error('Профиль изменился')
      if (item.file) {
        send('progress', 'Загрузка · ' + (rows.length + skipped + 1) + ' из ' + items.length)
        try {
          rows.push(await uploadAudio(client, p.kind, item, files, current))
        } catch {
          skipped++
        }
      } else if (/^\d+$/.test(item.id) && item.albumId) rows.push({ id: item.id, albumId: item.albumId })
      else skipped++
    }
    if (!current()) throw Error('Профиль изменился')
    const saved = await client.usersPlaylists(p.kind)
    const previous = saved.tracks.map((t) =>
      t.albumId ? { id: String(t.id), albumId: t.albumId } : { id: String(t.id) },
    )
    if (previous.map((x) => x.id).join() !== rows.map((x) => x.id).join() && rows.length) {
      let revision = saved.revision
      for (let i = 0; i < rows.length; i += 200) {
        if (!current()) throw Error('Профиль изменился')
        const diff = []
        if (i === 0 && previous.length)
          diff.push({ op: 'delete', from: 0, to: previous.length, tracks: previous })
        diff.push({ op: 'insert', at: i, tracks: rows.slice(i, i + 200) })
        const updated = await client.request.post(
          client.baseUrl + '/users/' + client.accountUid + '/playlists/' + p.kind + '/change-relative',
          { revision, diff: JSON.stringify(diff) },
        )
        if (!updated?.revision) throw Error()
        revision = updated.revision
      }
    }
    return { added: rows.length, skipped }
  } catch {
    throw Error('Приватный плейлист создан. Загрузка прервалась, проверьте его состав в Яндексе.')
  }
}
