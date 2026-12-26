import { openAsBlob } from 'node:fs'
import { extname } from 'node:path'

async function uploadAudio(client, kind, item, db, files) {
  let blob, ext
  if (item.file) {
    if (!Object.hasOwn(files, item.file)) throw Error('Файл потерян')
    ext = extname(files[item.file])
    if (!/^\.(mp3|wav|flac|ogg|m4a|opus|aac|webm)$/i.test(ext)) throw Error('Формат файла не поддерживается')
    blob = await openAsBlob(files[item.file])
  } else {
    const audio = db.audio[item.id]
    if (!audio) throw Error('Оригинал недоступен')
    const response = await fetch(audio.url, { signal: AbortSignal.timeout(90000) })
    if (!response.ok || Number(response.headers.get('content-length')) > 100000000)
      throw Error('Не удалось получить оригинал')
    blob = await response.blob()
    ext = '.mp3'
  }
  const uid = client.accountUid
  const name =
    [item.artist, item.title]
      .filter(Boolean)
      .join(' - ')
      .replace(/[\\/:*?"<>|]/g, ' ')
      .slice(0, 120) + ext
  const params = new URLSearchParams({ uid, 'playlist-id': uid + ':' + kind, path: name })
  const target = await client.request.post(client.baseUrl + '/loader/upload-url?' + params)
  if (!target?.['ugc-track-id'] || !target['post-target']) throw Error('Яндекс отклонил загрузку файла')
  const url = new URL(target['post-target'])
  if (url.protocol !== 'https:' || !/\.(yandex\.(ru|net|com)|yandexcloud\.net)$/.test(url.hostname))
    throw Error('Неподдерживаемый адрес загрузки')
  const body = new FormData()
  body.append('file', blob, name)
  const res = await fetch(url, {
    method: 'POST',
    body,
    signal: AbortSignal.timeout(120000),
    redirect: 'error',
  })
  if (!res.ok) throw Error('Яндекс не принял аудиофайл')
  const id = String(target['ugc-track-id'])
  await client.request
    .post(
      client.baseUrl + '/ugc/tracks/' + encodeURIComponent(id) + '/change',
      JSON.stringify({ title: item.title, artist: item.artist }),
    )
    .catch(() => {})
  return { id }
}
export async function exportPlaylist(client, title, items, db, files, send) {
  if (!client.accountUid || !items.length) throw Error('Для экспорта войдите в Яндекс и выберите треки')
  const p = await client.usersPlaylistsCreate(title.slice(0, 100), 'private')
  if (!p) throw Error('Плейлист не создан')
  const rows = []
  let skipped = 0
  try {
    for (const item of items) {
      if (item.file || item.audio) {
        send('progress', 'Загрузка · ' + (rows.length + skipped + 1) + ' из ' + items.length)
        try {
          rows.push(await uploadAudio(client, p.kind, item, db, files))
        } catch {
          skipped++
        }
      } else if (/^\d+$/.test(item.id) && item.albumId) rows.push({ id: item.id, albumId: item.albumId })
      else skipped++
    }
    const current = await client.usersPlaylists(p.kind)
    const previous = current.tracks.map((t) =>
      t.albumId ? { id: String(t.id), albumId: t.albumId } : { id: String(t.id) },
    )
    if (previous.map((x) => x.id).join() !== rows.map((x) => x.id).join() && rows.length) {
      let revision = current.revision
      for (let i = 0; i < rows.length; i += 200) {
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
