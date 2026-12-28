import assert from 'node:assert/strict'
import { personalLibrary } from '../src/fileTags.mjs'
import {
  fileMatchProfile, fileQuery, fileMatch, matchFiles, lyricCatalogId, lyricDefault,
} from '../src/fileMatches.mjs'

const local = Object.freeze({
  file: 'sample', id: 'local-sample', title: 'Проба', artist: 'Группа', titleFromFile: false,
  digest: 'c'.repeat(64), seconds: 214, format: 'FLAC',
})
const cover = 'https://avatars.yandex.net/get-music-content/42/sample/400x400'
const remote = Object.freeze({
  id: '390', title: local.title, artist: local.artist, album: 'Альбом', seconds: 213, year: 2020,
  cover, genre: 'rock', lyrics: 'Not for storage', audio: 'not-for-playback', file: 'no',
})
const account = { uid: '12' }
assert.equal(fileMatchProfile(account, {}), '12')
for (const [user, settings] of [
  [null, {}], [{ ...account, offline: true }, {}], [account, { privateMode: true }],
  [account, { autoFileMetadata: false }],
]) assert.equal(fileMatchProfile(user, settings), '')
for (const change of [
  { titleFromFile: true }, { titleFromFile: undefined }, { file: 'cloud-1' }, { digest: '' },
  { artist: 'Локальный файл' }, { artist: '' }, { artist: 'C:\\Music\\Personal' },
  { title: 'user@email.test' }, { title: 'https://private.test/file' }, { title: 'token=secret' },
  { title: 'Track.mp3' }, { title: 'My\\song' }, { seconds: 0 },
]) assert.equal(fileQuery({ ...local, ...change }), '', JSON.stringify(change))
assert.equal(fileQuery(local), 'Группа Проба')
for (const change of [
  { title: 'Проба (Live)' }, { artist: 'Чужой' }, { version: 'Remix' }, { seconds: 221 },
  { unavailable: true }, { seconds: 0 }, { id: 'bad' },
]) assert.equal(fileMatch(local, [{ ...remote, ...change }]), null)
assert.equal(fileMatch(local, [remote, { ...remote, id: '391' }]), null)
const hit = fileMatch(local, [remote])
assert.deepEqual(hit, { id: '390', cover, album: 'Альбом', genre: 'rock', year: 2020 })
assert.equal(fileMatch(local, [{ ...remote, cover: 'https://private.test/cover' }]).cover, undefined)
const tracks = [local, { ...local, file: 'other', id: 'local-other' }]
const search = []
let entries
const run = async (rows, previous = {}, options = {}) => matchFiles({
  files: rows, previous, owned: new Set(['sample']), signal: new AbortController().signal,
  search: async (query) => { search.push(query); return [remote] },
  publish: (result) => { entries = result },
  ...options,
})
await run(tracks)
assert.deepEqual(search, ['Группа Проба'])
assert.deepEqual(Object.keys(entries), ['sample'])
await run(tracks, entries)
assert.equal(search.length, 1)
const tagged = personalLibrary(tracks, {}, entries)
const projected = tagged.files[0]
assert.equal(projected.cover, cover)
assert.equal(projected.genre, 'rock')
assert.equal(projected.year, 2020)
assert.equal(projected.album, 'Альбом')
assert.equal(projected.file, local.file)
assert.equal(projected.id, local.id)
assert.equal(projected.audio, undefined)
assert.equal(projected.lyrics, undefined)
assert.equal(tagged.source(projected), local)
assert.equal(tagged.files[1], tracks[1])
assert.deepEqual(tagged.reconcile([], 'Альбом'), [local])
assert.equal(lyricCatalogId(projected), '390')
assert.equal(lyricDefault(projected), 'catalog')
const own = { ...local, cover: 'nm://app/files/art', genre: 'pop', lyrics: 'Own' }
const ownView = personalLibrary([own], { sample: { digest: own.digest, patch: { year: 1990 } } }, entries).files[0]
assert.equal(ownView.cover, own.cover)
assert.equal(ownView.genre, 'pop')
assert.equal(ownView.year, 1990)
assert.equal(lyricDefault(ownView), 'embedded')
assert.equal(lyricDefault(local), 'embedded')
assert.equal(lyricDefault(remote), 'embedded')
assert.equal(lyricDefault({ id: '392', audio: 'audio' }), 'original')
assert.equal(lyricCatalogId({ id: '392' }), '392')
for (const changes of [{ digest: 'd'.repeat(64) }, { title: 'Новое' }, { artist: 'Другой' }]) {
  const updated = { ...local, ...changes }
  assert.equal(personalLibrary([updated], {}, entries).files[0], updated)
}
const aborter = new AbortController()
await assert.rejects(run(tracks, {}, {
  signal: aborter.signal,
  search: async () => { aborter.abort(); return [remote] },
  publish: () => assert.fail('obsolete result'),
}), { name: 'AbortError' })
await run(tracks, {}, { search: async () => null, publish: () => assert.fail('outage persisted') })

const stem = { ...local, artist: 'Локальный файл', title: 'Группа — Проба', titleFromFile: true }
const { file: ignoredKey, audio: ignoredAudio, ...catalogTrack } = remote
const offline = {
  known: [[catalogTrack], [catalogTrack]], search: async () => assert.fail('filename was sent to search'),
}
let fromName
await run([stem], null, { ...offline, publish: (result) => { fromName = result } })
const parsedView = personalLibrary([stem], {}, fromName).files[0]
assert.equal(parsedView.cover, cover)
assert.equal(parsedView.title, 'Проба')
assert.equal(parsedView.artist, 'Группа')
assert.equal(parsedView.titleFromFile, true)
assert.equal(lyricCatalogId(parsedView), '390')
for (const title of [
  'Группа — Другая запись', 'Группа — Проба — Суффикс', 'Группа — Проба.mp3?token=abc',
  'C:\\private\\Группа — Проба', 'Группа — https://private.test', 'Группа — Проба (Live)',
]) {
  await run([{ ...stem, title }], null, { ...offline, publish: () => assert.fail('unconfirmed filename') })
}
await run([stem], null, {
  ...offline, known: [[catalogTrack, { ...catalogTrack, id: '439' }]], publish: () => assert.fail('ambiguous name'),
})
const refreshed = { ...local, digest: 'd'.repeat(64) }
await run([refreshed], entries)
assert.equal(personalLibrary([refreshed], {}, entries).files[0].cover, cover)
const many = Array.from({ length: 130 }, (_, i) => ({ ...local, file: 'clip' + i, title: 'Song ' + i }))
const lookups = []
await run(many, {}, {
  selected: 'clip70', owned: new Set(many.map((file) => file.file)),
  search: async (query) => { lookups.push(query); return [] },
})
assert.equal(lookups[0], 'Группа Song 70')
assert(lookups.includes('Группа Song 129') && lookups.includes('Группа Song 0'))
assert.equal(new Set(lookups).size, 120)
console.log('Local metadata lookups: ownership, private input, unique recording, cache, source identity, lyrics and cancellation passed')
