import { sensitiveText } from '../src/queryPrivacy.mjs'
import { bestAudio } from './quality.mjs'
import { catalogPreview, exportPlaylist } from './export.mjs'
import { yandexLibrary } from './yandex-library.mjs'
import { Client } from '@dvxch/yandex-music'
import { readFileSync, writeFileSync, renameSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { setTimeout as wait } from 'node:timers/promises'

const origin = 'https://api.music.yandex.net'
export const idOf = (value) => {
  const id = String(value)
  if (!/^\d{1,18}$/.test(id)) throw Error('Некорректный номер')
  return id
}
const validTrack = /^(?:\d{1,18}|[a-f\d]{8}-(?:[a-f\d]{4}-){3}[a-f\d]{12})$/i
function trackId(value) {
  if (!validTrack.test(String(value))) throw Error('Некорректный трек')
  return String(value)
}
function cover(raw) {
  const uri = raw?.coverUri || raw?.cover?.uri || raw?.cover?.itemsUri?.[0] || raw?.ogImage
  if (!uri) return ''
  return 'https://' + uri.replace(/^https?:\/\//, '').replace('%%', '400x400')
}
const artists = (item) => item.artists?.map((a) => a.name).join(', ') || ''
export const album = (a) => ({
  id: String(a.id),
  title: a.title,
  artist: artists(a),
  cover: cover(a),
  year: a.year || a.releaseDate?.slice(0, 4),
  ...(typeof a.releaseDate === 'string' && /^\d{4}-\d{2}-\d{2}/.test(a.releaseDate) && { releaseDate: a.releaseDate.slice(0, 10) }),
  artistId: a.artists?.[0]?.id,
  kind: 'album',
})
const artist = (a) => ({ id: String(a.id), title: a.name, cover: cover(a), kind: 'artist' })
const playlist = (p) => ({
  id: String(p.kind),
  count: p.trackCount,
  uid: p.owner?.uid || p.uid,
  title: p.title,
  cover: cover(p),
  artist: p.owner?.name,
  kind: 'playlist',
})
export function track(t, parent) {
  const a = t.albums?.[0] || parent
  return {
    id: String(t.id),
    title: t.title || 'Без названия',
    ...(typeof t.version === 'string' && t.version.trim() && { version: t.version.trim() }),
    ...(a?.genre && { genre: a.genre }),
    ...(t.bpm && { bpm: t.bpm }),
    ...(typeof t.mood === 'string' && { mood: t.mood }),
    artist: artists(t) || (a && artists(a)) || 'Неизвестный исполнитель',
    artistId: t.artists?.[0]?.id || a?.artists?.[0]?.id,
    album: a?.title,
    albumId: a?.id,
    ...(Number.isInteger(a?.year) && { year: a.year }),
    cover: cover(t) || cover(a),
    seconds: (t.durationMs || 0) / 1000,
    explicit: t.contentWarning === 'explicit' || t.explicit,
    unavailable: t.available === false,
  }
}
async function request(path) {
  const response = await fetch(origin + path, { signal: AbortSignal.timeout(14000) })
  if (!response.ok) throw Error('Яндекс Музыка · ' + response.status)
  return (await response.json()).result
}
export function atomic(file, data) {
  writeFileSync(file + '.new', data)
  renameSync(file + '.new', file)
}
function github(path) {
  if (
    !/^raw\.githubusercontent\.com\/(?:fcensor-data|S4YN3X|Hazzz895)\/F(?:k|ck)CensorData(?:_\d+)?\//i.test(
      path,
    )
  )
    throw Error('Источник недоступен')
  return 'https://' + path
}
export function replacements({ sources }) {
  const audio = {},
    tracks = {},
    albums = {},
    popular = {}
  for (const s of sources) {
    for (const store of s.tracksStorages || []) {
      for (const row of store.trackIds) {
        const id = idOf(row.id ?? row)
        audio[id] = {
          url: github(store.urlTemplate.replace('%%', id)) + (row.v ? '?v=' + idOf(row.v) : ''),
          seconds: row.durationMs / 1000 || 0,
        }
      }
    }
    for (const [id, t] of Object.entries(s.tracks)) {
      tracks[id] = {
        id,
        title: t.title,
        artist: artists(t),
        artistId: t.artists?.[0]?.id,
        cover: cover(t),
        seconds: t.durationMs / 1000 || 0,
        lyrics: t.__fckCensor?.lyrics,
      }
    }
    for (const [id, a] of Object.entries(s.albums)) {
      const item = album({ ...a, id })
      item.ids = a.volumes?.flat().map((x) => String(x.id)) || []
      albums[id] = item
      for (const key of item.ids) {
        if (!tracks[key]) tracks[key] = { id: key }
        if (item.title)
          Object.assign(tracks[key], {
            albumId: id,
            album: item.title,
            cover: tracks[key].cover || item.cover,
            artist: tracks[key].artist || item.artist,
            artistId: tracks[key].artistId || item.artistId,
          })
      }
    }
    for (const [id, a] of Object.entries(s.artists || {})) popular[id] = a.__fckCensor?.popular || []
  }
  for (const [id, row] of Object.entries(audio)) {
    tracks[id] ??= { id }
    tracks[id].audio = true
    if (row.seconds) tracks[id].seconds = row.seconds
  }
  return { audio, tracks, albums, popular }
}
// Only these messages can cross the UI boundary. OAuth and storage errors can contain private data.
class LoginError extends Error {}
const expiredCode = 'Срок действия кода истёк. Запросите новый код.'
function loginMessage(error, fallback) {
  if (error instanceof LoginError) return error.message
  if (error.code === 'access_denied') return 'Вход отклонён в Яндексе. Чтобы повторить, запросите новый код.'
  if (error.code === 'expired_token' || error.code === 'code_expired') return expiredCode
  if (error.code === 'invalid_grant') return 'Код больше не действует. Запросите новый код.'
  if (error.code === 'invalid_client') return 'Яндекс отклонил запрос приложения. Проверьте обновления noctlume.'
  if (error.status === 429) return 'Слишком много запросов к Яндексу. Попробуйте позже.'
  if (error.retryable) return 'Не удалось связаться с Яндексом. Проверьте подключение и повторите вход.'
  return fallback
}

async function deviceLogin(signal, showCode) {
  const auth = new Client().withOptions({ signal, deadline: 15000 })
  const code = await auth.requestDeviceCode(undefined, 'noctlume')
  signal.throwIfAborted()
  const expires = Number(code.expiresIn)
  const userCode = Number.isSafeInteger(code.userCode) ? String(code.userCode) : code.userCode
  if (
    typeof userCode !== 'string' || !userCode.trim() ||
    typeof code.deviceCode !== 'string' || !code.deviceCode.trim() ||
    !Number.isSafeInteger(expires) || expires <= 0 || expires * 1000 > 2 ** 31 - 1
  ) {
    throw new LoginError('Яндекс не прислал действительный код. Запросите новый код.')
  }
  const deadline = Date.now() + expires * 1000
  let interval = (Number.isFinite(code.interval) && code.interval >= 1 ? code.interval : 5) * 1000
  let failures = 0
  showCode({ code: userCode.trim(), expires })
  // Retry only polls for the same device code, never the request that issues a new one.
  while (Date.now() < deadline) {
    signal.throwIfAborted()
    let delay = interval
    try {
      const poll = auth.withOptions({ deadline: Math.min(15000, deadline - Date.now()) })
      const result = await poll.pollDeviceTokenOnce(code.deviceCode)
      signal.throwIfAborted()
      if (Date.now() >= deadline) break
      if (result === 'slow_down') {
        interval += 5000
        delay = interval
      } else if (result !== 'pending') {
        if (typeof result?.accessToken !== 'string' || !result.accessToken.trim())
          throw new LoginError('Яндекс не подтвердил вход. Запросите новый код.')
        return result
      }
      failures = 0
    } catch (error) {
      if (Date.now() >= deadline) break
      if (!error.retryable || failures >= 3) throw error
      delay = Math.max(interval * 2 ** failures, error.retryAfterMs ?? 0)
      failures++
    }
    // A Windows timer can wake just before the requested interval. Never poll
    // twice inside one interval, including when it ends at the code deadline.
    const nextPoll = Math.min(deadline, Date.now() + delay)
    for (let ms = nextPoll - Date.now(); ms > 0; ms = nextPoll - Date.now()) {
      await wait(ms, undefined, { signal })
    }
  }
  throw new LoginError(expiredCode)
}

export function setupCatalog(folder, safeStorage, send, files) {
  const credentials = join(folder, 'session.bin')
  const cache = join(folder, 'versions.json')
  let db = { tracks: {}, audio: {}, albums: {}, popular: {} }
  let client = new Client(),
    controller,
    sessionNumber = 0
  try {
    db = replacements(JSON.parse(readFileSync(cache, 'utf8')))
  } catch {}
  let offlineIdentity = null
  const account = () =>
    client.accountUid
      ? {
          name: client.me?.account?.displayName || client.me?.account?.login || 'Яндекс',
          uid: client.accountUid,
        }
      : offlineIdentity
  function save(token) {
    try {
      if (!safeStorage.isEncryptionAvailable()) throw Error()
      atomic(credentials, safeStorage.encryptString(JSON.stringify(token)))
    } catch {
      throw new LoginError('Не удалось сохранить вход на компьютере. Проверьте доступ к папке профиля и свободное место.')
    }
  }
  async function connect(token, number, signal) {
    if (number !== sessionNumber) return
    const c = new Client({
      token: token.accessToken,
      onUnauthorized: async () => {
        if (!token.refreshToken || (client !== c && number !== sessionNumber)) return
        const next = await c.withOptions({ signal, deadline: 15000 }).refreshAccessToken(token.refreshToken)
        if (client !== c && number !== sessionNumber) return
        token = { ...next, refreshToken: next.refreshToken || token.refreshToken, identity: token.identity }
        if (client === c) save(token)
        return token.accessToken
      },
    })
    await c.withOptions({ signal, deadline: 20000 }).init()
    if (number !== sessionNumber) return
    if (!c.accountUid) throw Error('Не удалось получить профиль Яндекса')
    token.identity = { uid: c.accountUid, name: c.me?.account?.displayName || c.me?.account?.login || 'Яндекс' }
    save(token)
    offlineIdentity = null
    client = c
    send('account', account())
  }
  async function restore() {
    const number = sessionNumber
    try {
      let token = JSON.parse(safeStorage.decryptString(readFileSync(credentials)))
      if (token.identity?.uid && number === sessionNumber) offlineIdentity = { ...token.identity, offline: true }
      if (token.expiresAt < Date.now() && token.refreshToken) {
        const next = await client.refreshAccessToken(token.refreshToken)
        token = { ...next, refreshToken: next.refreshToken || token.refreshToken }
      }
      await connect(token, number)
    } catch (e) {
      if (number === sessionNumber && e.code !== 'ENOENT') send('notice', 'Не удалось восстановить вход в Яндекс')
    }
  }
  function stopLogin() {
    sessionNumber++
    controller?.abort()
    controller = undefined
  }
  function login() {
    stopLogin()
    const number = sessionNumber
    controller = new AbortController()
    const { signal } = controller
    let failure = 'Не удалось получить код у Яндекса. Повторите вход.'
    deviceLogin(signal, (code) => {
      failure = 'Яндекс не подтвердил вход. Запросите новый код.'
      send('code', code)
    })
      .then((token) => {
        failure = 'Вход подтверждён, но профиль Яндекс Музыки недоступен. Повторите вход позже.'
        return connect(token, number, signal)
      })
      .catch((error) => {
        if (!signal.aborted) send('authError', loginMessage(error, failure))
      })
      .finally(() => {
        if (controller?.signal === signal) controller = undefined
      })
  }
  let updating, exporting, favoriteRequest
  async function refresh() {
    if (updating) return updating
    updating = (async () => {
      const res = await fetch(
        'https://raw.githubusercontent.com/fcensor-data/FkCensorData/main/list_v2.json',
        { signal: AbortSignal.timeout(20000) },
      )
      if (!res.ok) throw Error('База версий недоступна')
      const data = await res.json()
      const next = replacements(data)
      atomic(cache, JSON.stringify(data))
      db = next
      send('versions', versions())
    })().finally(() => {
      updating = null
    })
    return updating
  }
  const versions = () => ({ tracks: db.tracks, albums: db.albums, count: Object.keys(db.audio).length })
  const details = async (ids, source, check) => {
    ids = ids.map(String).filter((id) => validTrack.test(id))
    const rows = []
    for (let i = 0; i < ids.length; i += 100) {
      check?.()
      if (source !== client) throw Error('Аккаунт изменился')
      const batch = ids.slice(i, i + 100)
      const found = await source.tracks(batch)
      check?.()
      const byId = new Map(found.filter(Boolean).map((t) => [String(t.id), track(t)]))
      rows.push(...batch.map((id) => byId.get(id)).filter(Boolean))
    }
    return rows
  }
  const methods = {
    login,
    stopLogin,
    account,
    versions,
    refresh,
    async trackDetails(id) {
      const [item] = await details([trackId(id)], client)
      if (!item) throw Error('Нет доступа к записи')
      return { title: item.title, artist: item.artist, artistId: item.artistId, cover: item.cover, tracks: [item] }
    },
    async sharedTracks(ids) {
      if (!account() || !Array.isArray(ids) || !ids.length || ids.length > 1000)
        throw Error('Откройте список заново')
      return details([...new Set(ids.map(idOf))], client)
    },
    logout() {
      stopLogin()
      rmSync(credentials, { force: true })
      offlineIdentity = null
      client = new Client()
      send('account', null)
    },
    async chart() {
      const result = await request('/landing3/chart')
      return result.chart.tracks.filter((x) => x.track).map((x) => track(x.track))
    },
    async search(query, page = 0) {
      if (sensitiveText(query)) throw Error('Введите название или исполнителя')
      const res = await request(
        '/search?type=all&page=' + idOf(page) + '&text=' + encodeURIComponent(query.slice(0, 250)),
      )
      return {
        tracks: (res.tracks?.results || []).map((t) => track(t)),
        artists: (res.artists?.results || []).map(artist),
        albums: [...(res.albums?.results || []), ...(res.podcasts?.results || [])].map(album),
        playlists: (res.playlists?.results || []).map(playlist),
        episodes: (res.podcast_episodes?.results || []).map((t) => track(t)),
      }
    },
    async album(key, enabled) {
      const id = idOf(key)
      const supplement = enabled && db.albums[id]
      const raw = supplement?.title ? null : await request('/albums/' + id + '/with-tracks')
      const items = raw?.volumes?.flat().map((t) => track(t, raw)) || []
      return {
        ...(raw ? album(raw) : supplement),
        tracks: supplement?.ids.length
          ? supplement.ids.map((key) => items.find((t) => t.id === key) || db.tracks[key]).filter(Boolean)
          : items,
      }
    },
    async artist(key, enabled) {
      const id = idOf(key)
      const a = await request('/artists/' + id + '/brief-info')
      const extra = enabled
        ? Object.values(db.albums).filter((x) => String(x.artistId) === id && x.title)
        : []
      const top = enabled ? (db.popular[id] || []).map((k) => db.tracks[k]).filter(Boolean) : []
      return {
        ...artist(a.artist),
        bio: a.artist.description?.text,
        verified: a.artist.verified,
        tracks: [...top, ...(a.popularTracks || []).map((t) => track(t))],
        albums: [
          ...extra,
          ...(a.albums || []).filter((x) => !extra.some((y) => y.id === String(x.id))).map(album),
        ],
        artists: (a.similarArtists || []).map(artist),
      }
    },
    async playlist(kind, uid) {
      const source = client
      const p = await source.usersPlaylists(idOf(kind), idOf(uid))
      if (!p) throw Error('Плейлист недоступен')
      const rows = p.tracks || []
      const missing = rows.filter((t) => !t?.track && t?.id).map((t) => t.id)
      const extra = missing.length ? await details(missing, source) : []
      const byId = new Map(extra.map((t) => [t.id, t]))
      return {
        ...playlist(p),
        tracks: rows.map((t) => (t?.track ? track(t.track) : byId.get(String(t?.id)))).filter(Boolean),
      }
    },
    async avatar() {
      const source = client
      if (!source.accountUid) return ''
      const res = await fetch('https://login.yandex.ru/info?format=json', {
        headers: { Authorization: 'OAuth ' + source.token },
        signal: AbortSignal.timeout(9000),
        redirect: 'error',
      })
      if (!res.ok) throw Error('Не удалось получить фото профиля')
      const { default_avatar_id: id, is_avatar_empty: empty } = await res.json()
      return source === client && !empty && id && /^[\w-]+(?:\/[\w-]+)*$/.test(id)
        ? 'https://avatars.yandex.net/get-yapic/' + id + '/islands-200'
        : ''
    },
    cancelFavorites(ticket) {
      if (ticket && ticket === favoriteRequest) favoriteRequest = null
    },
    async favorites(ticket) {
      const source = client
      if (!account()) throw Error('Сначала войдите в Яндекс')
      if (ticket) favoriteRequest = ticket
      const check = () => {
        if (ticket && ticket !== favoriteRequest) throw Error('Обновление отменено')
        if (source !== client) throw Error('Аккаунт изменился')
      }
      try {
        const likes = await source.usersLikesTracks()
        check()
        if (!Array.isArray(likes?.tracks)) throw Error('Не удалось получить список любимых треков')
        const times = new Map(likes.tracks.map(t => [String(t?.id), Date.parse(t?.timestamp)]))
        const result = await details(likes.tracks.map(t => t?.id), source, check)
        return result.map(t => Number.isSafeInteger(times.get(t.id)) ? { ...t, likedAt: times.get(t.id) } : t)
      } finally {
        if (favoriteRequest === ticket) favoriteRequest = null
      }
    },
    async playlists() {
      if (!account()) throw Error('Сначала войдите в Яндекс')
      const [own, saved] = await Promise.allSettled([
        client.usersPlaylistsList(),
        client.usersLikesPlaylists(),
      ])
      if (own.status === 'rejected' && saved.status === 'rejected')
        throw Error('Яндекс не ответил. Обновите плейлисты.')
      const rows = [...(own.value || []), ...(saved.value || []).map((l) => l?.playlist)]
      const items = new Map()
      for (const row of rows) {
        if (!row?.kind || !(row.owner?.uid || row.uid)) continue
        const p = playlist(row),
          key = p.uid + ':' + p.id
        if (!items.has(key)) items.set(key, p)
      }
      return { items: [...items.values()], partial: own.status === 'rejected' || saved.status === 'rejected' }
    },
    async library() {
      const [tracks, lists] = await Promise.all([methods.favorites(), methods.playlists()])
      return { tracks, playlists: lists.items }
    },
    async like(id, on) {
      if (!account()) throw Error('Войдите в Яндекс')
      const ok = await (on
        ? client.usersLikesTracksAdd(trackId(id))
        : client.usersLikesTracksRemove(trackId(id)))
      if (!ok) throw Error('Не удалось изменить лайк')
    },
    async catalogPreview(title, items, context) {
      return catalogPreview(client,items,files,context)
    },
    async upload(title, items, context) {
      if (exporting) throw Error('Уже идёт экспорт плейлиста')
      exporting = true
      try {
        const source = client
        return await exportPlaylist(source, title, items, files, send, context,
          () => source === client && String(client?.accountUid)===context?.uid)
      } finally {
        exporting = false
        send('progress', '')
      }
    },
    async wave(last) {
      if (account()) {
        const result = await client.rotorStationTracks(
          'user:onyourwave',
          true,
          last ? trackId(last) : undefined,
        )
        return result.sequence.filter((x) => x.track).map((x) => track(x.track))
      }
      return methods.similar(last)
    },
    async similar(id) {
      const r = await client.tracksSimilar(trackId(id))
      return r.similarTracks.map((t) => track(t))
    },
    async lyrics(id, original) {
      const path = original && db.tracks[trackId(id)]?.lyrics
      if (path) {
        const r = await fetch(github(path), { signal: AbortSignal.timeout(8000) })
        if (r.ok) return r.text()
      }
      for (const format of ['LRC', 'TEXT']) {
        try {
          const l = await client.tracksLyrics(trackId(id), format)
          const txt = await l?.fetchLyrics()
          if (txt) return txt
        } catch {}
      }
      throw Error('Текст недоступен для этой записи')
    },
    async stream(id, original, quality) {
      id = trackId(id)
      if (original && db.audio[id]) return { url: db.audio[id].url, tag: 'Оригинал' }
      const source = client
      if (quality === 'best') {
        if (source.accountUid) {
          const best = await bestAudio(source, id).catch(() => null)
          if (source !== client) throw Error('Аккаунт изменился')
          if (best) return { ...best, preferred: true }
        }
        quality = 320
      }
      const info = await source.tracksDownloadInfo(id)
      const selected = info
        .filter((x) => ['mp3', 'flac', 'aac', 'ogg'].includes(x.codec))
        .sort(
          (a, b) =>
            Number(!!a.preview) - Number(!!b.preview) ||
            Math.abs(a.bitrateInKbps - quality) - Math.abs(b.bitrateInKbps - quality),
        )[0]
      if (!selected) throw Error('Запись недоступна для этого аккаунта')
      return {
        url: await selected.getDirectLink(),
        tag: selected.preview
          ? 'Фрагмент'
          : selected.codec === 'flac'
            ? 'FLAC · Lossless'
            : selected.codec.toUpperCase() + ' · ' + selected.bitrateInKbps + ' кбит/с',
      }
    },
  }
  return { methods, restore, library: yandexLibrary(folder, () => client, files) }
}
