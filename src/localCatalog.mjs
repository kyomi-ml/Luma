// Navigation keys are derived from the tags. They never become service IDs or playback IDs.
const collator = new Intl.Collator('ru', { numeric: true, sensitivity: 'base' })
const clean = (s) => (typeof s === 'string' ? s.trim().replace(/\s+/g, ' ') : '')
const key = (s) => clean(s).normalize('NFKC').toLowerCase()
const searchable = (s) => key(s).replace(/ё/g, 'е')
const number = (n) => (Number.isSafeInteger(n) && n > 0 ? n : 0)
const various = (name) => /^(various(?: artists)?|разные (?:артисты|исполнители)|v\.?a\.?)$/i.test(name)
const performer = (track) => {
  const name = clean(track.artist)
  return name === 'Локальный файл' ? '' : name
}

export const localSearchTabs = ['Треки', 'Альбомы', 'Артисты']
export const isLocalPage = (kind) => kind === 'localArtist' || kind === 'localAlbum'

function artistCard(name) {
  if (!name || various(name)) return null
  return { kind: 'localArtist', id: 'artist:' + key(name), title: name }
}

export function albumCard(track) {
  const title = clean(track.album)
  if (!title) return null
  const credit = clean(track.albumArtist)
  const compilation = various(credit) || (!credit && track.compilation === true)
  const artist = compilation ? 'Разные исполнители' : credit || performer(track)
  const year = number(track.year)
  const release = key(track.mbReleaseId)
  const identity = release ? ['mb', release] : [key(title), key(artist), year]
  return { kind: 'localAlbum', id: 'album:' + JSON.stringify(identity), title, artist, year: year || '' }
}

// Only records in the local library get file routes. Keep service IDs for online songs
// with a local replacement, and always look up the latest tags for a saved queue entry.
export function catalogRoute(item, kind, localIndex) {
  if (!item) return null
  if (item.kind === 'localAlbum') return kind === 'artist' ? artistCard(item.artist) : null
  const file = localIndex.get(item.id)
  if (file) return kind === 'artist' ? artistCard(performer(file)) : albumCard(file)
  const id = item[kind + 'Id']
  return id ? { kind, id, title: item[kind] } : null
}

export function sortCards(cards, order = 'title') {
  return [...cards].sort((a, b) => {
    if (order === 'year' && (b.year || 0) !== (a.year || 0)) return (b.year || 0) - (a.year || 0)
    if (order === 'artist') {
      const byArtist = collator.compare(a.artist || '', b.artist || '')
      if (byArtist) return byArtist
    }
    return (
      collator.compare(a.title, b.title) ||
      collator.compare(a.artist || '', b.artist || '') ||
      (a.year || 0) - (b.year || 0) ||
      collator.compare(a.id, b.id)
    )
  })
}

function trackOrder(a, b) {
  return (
    (number(a.discNumber) || 1) - (number(b.discNumber) || 1) ||
    (number(a.trackNumber) || Number.MAX_SAFE_INTEGER) - (number(b.trackNumber) || Number.MAX_SAFE_INTEGER) ||
    collator.compare(a.title, b.title) ||
    collator.compare(a.id, b.id)
  )
}

function add(index, card, track) {
  let group = index.get(card.id)
  if (!group) {
    group = { card, tracks: [] }
    index.set(card.id, group)
  }
  group.tracks.push(track)
  group.card.count = group.tracks.length
  if (!group.card.cover && track.cover) group.card.cover = track.cover
  return group
}

// Defer indexing until an artist or album is requested. Track search and playback
// should not have to build every artist page at startup.
export function createLocalCatalog(files) {
  const artists = new Map()
  const albums = new Map()
  let indexed = false
  function index() {
    if (indexed) return
    for (const track of files) {
      const album = albumCard(track)
      const record = album && add(albums, album, track)
      const singer = artistCard(performer(track))
      const owner = album && artistCard(album.artist)
      for (const card of [singer, owner?.id !== singer?.id ? owner : null]) {
        if (!card) continue
        const group = add(artists, card, track)
        if (record) {
          group.albums ??= new Set()
          group.albums.add(record.card)
        }
      }
    }
    indexed = true
  }
  function cards(category) {
    index()
    const groups = category === 'albums' ? albums : artists
    return Array.from(groups.values(), (group) => group.card)
  }
  function page(route) {
    if (!isLocalPage(route.kind)) return null
    index()
    const album = route.kind === 'localAlbum'
    const group = (album ? albums : artists).get(route.id)
    if (!group) return null
    const tracks = [...group.tracks].sort((a, b) => {
      if (album) return trackOrder(a, b)
      return (
        (number(b.year) - number(a.year)) ||
        collator.compare(a.album || '', b.album || '') ||
        trackOrder(a, b)
      )
    })
    return { ...group.card, tracks, albums: sortCards(group.albums || [], 'year') }
  }
  function search(category, query) {
    if (!['tracks', 'albums', 'artists'].includes(category)) return []
    const terms = searchable(query).split(' ').filter(Boolean)
    const tracks = category === 'tracks'
    const matches = (tracks ? files : cards(category)).filter((item) => {
      const text = searchable([item.title, item.album, item.artist, item.albumArtist, item.year].join(' '))
      return terms.every((part) => text.includes(part))
    })
    return tracks ? matches : sortCards(matches)
  }
  return { cards, page, search }
}
