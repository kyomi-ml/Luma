import { taggedSample } from './catalog-fixture.mjs'
import assert from 'node:assert/strict'
import { otherLayout, canIndex, indexedSearch } from '../src/librarySearch.mjs'
assert.equal(otherLayout('ghbdtn'), 'привет')
assert.equal(otherLayout('руддщ'), 'hello')
assert.equal(otherLayout('mix трек'), '')
assert(!canIndex(new Array(1500), 'аб я'))
assert(canIndex(new Array(1500), 'три'))
const pending = Promise.withResolvers()
const calls = []
const controller = new AbortController()
const late = indexedSearch(async (method, body) => {
  assert.equal(method, 'searchLocal')
  calls.push(body)
  if (!body.cancel) return pending.promise
}, 'rbyj', controller.signal)
controller.abort()
pending.resolve([0])
await assert.rejects(late, { name: 'AbortError' })
assert.equal(calls.length, 2)
assert.equal(calls[0].layout, 'кино')
assert.equal(calls[0].spelling, true)
assert.deepEqual(calls[1], { cancel: calls[0].requestId })
await assert.rejects(indexedSearch(async () => calls.push('unexpected'), 'kino', controller.signal), { name: 'AbortError' })
const done = new AbortController()
assert.deepEqual(await indexedSearch(async (_, body) => {
  calls.push(body)
  return [1, 0]
}, 'Kino', done.signal), [1, 0])
done.abort()
assert.equal(calls.length, 3)
assert(calls[2].requestId > calls[0].requestId)
console.log('PASS cancellation only during a pending local query, late results rejected')
import { mkdtemp, realpath, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { inspectAudio, readCatalogTags } from '../desktop/folders.mjs'
import { readMissingTags, mergeMissingTags } from '../src/reindexTags.mjs'
import { catalogRoute, createLocalCatalog, isLocalPage, sortCards } from '../src/localCatalog.mjs'

const file = (id, fields = {}) =>
  Object.freeze({ id: 'local-' + id, file: id, title: 'Track ' + id, artist: 'Art', album: 'Set', ...fields })
const last = file('b', { discNumber: 2, trackNumber: 1 })
const second = file('c', { discNumber: 1, trackNumber: 2, cover: 'art' })
const first = file('z', { artist: ' art ', album: 'SET', discNumber: 1, trackNumber: 1 })
const old = file('10')
const older = file('9')
const unknown = file('0', { artist: 'Локальный файл', album: '' })
const other = file('a', { artist: 'Other' })
const reissue = file('r', { year: 2020 })
const recent = file('q', { year: 2025 })
const files = Object.freeze([last, old, older, second, first, unknown, other, reissue, recent])
const index = new Map(files.map((item) => [item.id, item]))
const catalog = createLocalCatalog(files)
const variants = createLocalCatalog([{ title: 'Огонь', artist: 'Кино' }, { title: 'Кино' }, { title: 'Kino' }])
assert.deepEqual(variants.search('tracks', 'kino', true).map((t) => t.title), ['Kino', 'Кино', 'Огонь'])
assert.deepEqual(variants.search('tracks', 'rbyj', true).map((t) => t.title), ['Кино', 'Огонь'])
assert.equal(variants.search('tracks', 'книо', true).length, 0)
const longPhrase = Array.from({ length: 17 }, (_, i) => 'word' + i).join('-')
const exactRows = [
  { title: 'Cat' }, { title: 'C++' }, { title: 'C++ Guide' }, { title: 'Сочи' },
  { title: longPhrase.slice(0, -7) }, { title: longPhrase },
  { title: 'AC DC' }, { title: 'AC/DC' },
]
const exact = createLocalCatalog(exactRows)
assert.deepEqual(exact.search('tracks', 'C++', true), [exactRows[1], exactRows[2]])
assert.deepEqual(exact.search('tracks', 'AC/DC', true), [exactRows[7]])
assert.deepEqual(exact.search('tracks', longPhrase, true), [exactRows[5]])
// Keep the same priority and distance rules as SQLite, including short terms.
const ordered = [
  { title: '42', album: 'Кино' }, { title: 'Кинотеатр' }, { title: 'Кино' },
  { title: 'Группа', artist: 'Кино' }, { title: 'Про кино' }, { title: 'Фильм', artist: 'Киностудия' },
]
const order = createLocalCatalog(ordered)
for (const query of ['кино', 'kino', 'rbyj']) {
  assert.deepEqual(order.search('tracks', query, true), [2, 3, 1, 5, 4, 0].map((i) => ordered[i]))
}
assert.deepEqual(order.search('tracks', 'kino 42', true), [ordered[0]])
console.log('PASS submitted local searches preserve punctuation, every term and SQLite ranking')
const album = catalogRoute(first, 'album', index)
const artist = catalogRoute(first, 'artist', index)
assert.equal(artist.kind, 'localArtist')
assert.equal(album.kind, 'localAlbum')
assert(isLocalPage(album.kind) && isLocalPage(artist.kind))
assert.deepEqual(catalog.page(album).tracks, [first, second, older, old, last])
assert.deepEqual(catalog.page(album).tracks, createLocalCatalog([...files].reverse()).page(album).tracks)
assert.equal(catalog.page(album).cover, 'art')
assert.equal(catalog.page(album).count, 5)
assert.deepEqual(catalog.page(artist).albums.map((item) => item.year), [2025, 2020, ''])
assert.equal(catalog.cards('albums').length, 4)
assert.equal(catalog.cards('artists').length, 2)
assert.equal(catalogRoute(unknown, 'artist', index), null)
assert.equal(catalogRoute(unknown, 'album', index), null)
assert.equal(createLocalCatalog([]).page(album), null)
assert.equal(catalog.page({ ...album, kind: 'album' }), null)
assert.equal(catalog.page({ ...artist, kind: 'localAlbum' }), null)
assert.equal(catalogRoute({ ...first, album: 'Old metadata' }, 'album', index).id, album.id)
const service = { id: '123', albumId: 7, artistId: 23, album: 'Set', artist: 'Art', file: 'replacement' }
assert.deepEqual(catalogRoute(service, 'album', index), { kind: 'album', id: 7, title: 'Set' })
assert.deepEqual(catalogRoute(service, 'artist', index), { kind: 'artist', id: 23, title: 'Art' })
console.log('PASS local navigation, multiple discs, legacy files, years, cover, stale pages and service routes')

const a = file('v1', { artist: 'Ёлка', album: 'Mix 2', compilation: true })
const b = file('v2', { artist: 'Another', album: 'Mix 2', albumArtist: 'Various Artists' })
const c = file('v3', { artist: 'Ёлка', album: 'Mix 10', albumArtist: 'Lead' })
const d = file('v4', { artist: 'Lead', album: 'Mix 10' })
const tracks = [c, a, b, d]
const mix = createLocalCatalog(tracks)
const byId = new Map(tracks.map((t) => [t.id, t]))
const [compilation, duo] = sortCards(mix.cards('albums'))
assert.equal(compilation.title, 'Mix 2')
assert.equal(compilation.artist, 'Разные исполнители')
assert.deepEqual(mix.page(compilation).tracks, [a, b])
assert.equal(catalogRoute(compilation, 'artist', byId), null)
assert.deepEqual(mix.page(catalogRoute(duo, 'artist', byId)).tracks, [c, d])
assert.deepEqual(mix.page(catalogRoute(a, 'artist', byId)).tracks, [a, c])
assert.equal(mix.cards('artists').length, 3)
assert.deepEqual(mix.search('albums', ' lead  MIX '), [duo])
assert.deepEqual(mix.search('tracks', 'елка 2'), [a])
assert.equal(mix.search('artists', 'елка')[0].title, 'Ёлка')
assert.deepEqual(mix.search('playlists', 'Mix'), [])
assert.equal(sortCards(catalog.cards('albums'), 'year')[0].year, 2025)
assert.equal(sortCards(catalog.cards('albums'), 'artist').at(-1).artist, 'Other')
const same = createLocalCatalog([file('m1', { mbReleaseId: 'A' }), file('m2', { mbReleaseId: 'B' })])
assert.equal(same.cards('albums').length, 2)
console.log('PASS album credits, compilations, artist participation, release IDs, natural sort and local search')

// The Windows CI account may have a short (8.3) TEMP alias. A folder picker returns the canonical path.
const tmp = await mkdtemp(join(await realpath(tmpdir()), 'noctlume-local-catalog-'))
try {
  const path = join(tmp, 'sample.mp3')
  await writeFile(path, taggedSample)
  const mounted = { clip: path }
  const read = (keys) => readCatalogTags(mounted, keys)
  await assert.rejects(read(Array(9).fill('clip')), /размер/)
  assert.deepEqual(await read(['unmounted', path, 'constructor']), [null, null, null])
  const manual = {
    id: 'local-clip', file: 'clip', title: 'Edited title', artist: '', album: 'Edited album',
    year: 2011, lyrics: 'Local', cover: 'art', digest: 'unchanged',
  }
  const rows = [manual, file('missing')]
  const report = []
  const plan = await readMissingTags(rows, read, new AbortController().signal, (n) => report.push(n))
  assert.deepEqual(report, [2])
  assert.equal(plan.skipped, 1)
  assert.equal(plan.patches.size, 1)
  assert.equal(manual.discNumber, undefined)
  const updated = mergeMissingTags(rows, plan)
  assert.equal(updated.changed, 1)
  assert.equal(updated.files[1], rows[1])
  assert.deepEqual(updated.files[0], {
    ...manual, albumArtist: 'Host', compilation: true, trackNumber: 7, discNumber: 2,
  })
  assert.equal(mergeMissingTags(updated.files, plan).changed, 0)
  assert.equal(mergeMissingTags([{ ...manual, digest: 'new' }], plan).changed, 0)
  assert.equal(mergeMissingTags([{ ...manual, discNumber: 3 }], plan).files[0].discNumber, 3)
  const stop = new AbortController()
  await assert.rejects(
    readMissingTags(rows, async (batch) => {
      stop.abort()
      return read(batch)
    }, stop.signal, () => assert.fail('Unexpected progress after cancellation')),
    { name: 'AbortError' },
  )
  await assert.rejects(readMissingTags(rows, async () => [], new AbortController().signal), /неполные/)
  console.log('PASS bounded reindex, missing files, cancellation, retry, edits and conflict preservation')
  for (const root of [tmp, null]) {
    const { track } = await inspectAudio(path, root, tmp, 'sample')
    assert.equal(track.albumArtist, 'Host')
    assert.equal(track.discNumber, 2)
    assert.equal(track.trackNumber, 7)
    assert.equal(track.year, 2021)
    assert.equal(track.compilation, true)
    assert.equal(track.artistId, undefined)
    assert.equal(track.albumId, undefined)
  }
} finally {
  await rm(tmp, { recursive: true, force: true })
}
console.log('PASS file and folder import with ID3 album artist, year, compilation, disc and track tags')
