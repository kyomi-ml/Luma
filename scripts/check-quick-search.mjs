import assert from 'node:assert/strict'
import { playlistFileSource } from '../src/playlistSources.mjs'
import {
  collectTop,
  findTop,
  makeEntry,
  oneTypo,
  parseMusicLink,
  sensitiveText,
  searchTerms,
  updateHistory,
  recentQueries,
  mergeSearch,
} from '../src/quickSearch.mjs'

const songs = [
  ['Кинотеатр', 'Артист'],
  ['Фонари', 'Кино'],
  ['Кино', 'Тест'],
  ['Kino', 'No. 4'],
  ['Граница', 'Группа'],
  ['Other', 'Test', 'Street Lights'],
]
const ids = (q) => findTop(songs, q).map((hit) => hit.i)
assert.deepEqual(ids('кино').slice(0, 4), [2, 1, 0, 3])
assert.deepEqual(ids('kino').slice(0, 4), [3, 2, 1, 0])
assert.ok(ids('rbyj').includes(2))
assert.deepEqual(findTop([['Кино']], 'книо').map((hit) => hit.i), [0])
assert.deepEqual(findTop([['kilo'], ['klio']], 'klio').map((hit) => hit.i), [1, 0])
assert.deepEqual(findTop([['Кино']], 'кни'), [])
assert.deepEqual(findTop([['Кино']], 'кнйо'), [])
assert.deepEqual(ids('грнаица'), [4])
assert.ok(ids('lights street').includes(5))
assert.equal(oneTypo('ааа', 'ааб'), false)
for (const [a, b] of [
  ['abcdef', 'abcdf'],
  ['abcd', 'acbd'],
  ['abcd', 'abxcd'],
  ['kiro', 'kino'],
])
  assert.equal(oneTypo(a, b), true)
assert.equal(oneTypo('abcde', 'abxdey'), false)
assert.equal(ids('фы').length, 0)
assert.deepEqual(ids('!'), [])
assert.deepEqual(parseMusicLink('https://music.yandex.ru/album/42/track/77?source=copy'), {
  kind: 'track',
  id: '77',
})
assert.deepEqual(parseMusicLink('https://music.yandex.com/artist/1'), { kind: 'artist', id: '1' })
for (const bad of [
  'https://music.yandex.ru.evil/track/1',
  'https://music.yandex.ru@localhost/track/1',
  'https://music.yandex.ru/track/1/secret',
  'file:///c:/user/a',
  'https://music.yandex.ru/track/0',
  'access_token=secret',
  'example.org/p?secret=a',
  'D:\\music',
  'ftp://site',
  'www.example.org',
  'example.com',
  'music.example.com?key=test',
  'music.example.com#song',
]) {
  assert.equal(parseMusicLink(bad), undefined)
  assert.ok(sensitiveText(bad), bad)
  assert.deepEqual(updateHistory([], bad), [])
}
let list = []
for (let i = 0; i < 34; i++) list = updateHistory(list, String(i))
assert.equal(list.length, 30)
const past = [
  { source: 'На устройстве', text: 'Private' },
  { source: 'Яндекс', text: 'Other' },
  { source: 'Все', text: 'OTHER' },
  { source: 'unknown', text: 'Unknown' },
  { source: 'Все', text: 123 },
]
assert.deepEqual(recentQueries(past), past.slice(0, 2))
assert.deepEqual(updateHistory(past, 'other', true), past.slice(0, 1))
assert.deepEqual(updateHistory(past, 'OTHER'), [{ source: 'Все', text: 'OTHER' }, past[0]])
assert.equal(updateHistory(list, '> Music'), list)
const a = { id: 'local-1' }, b = { id: 'local-2' }, c = { id: '202' }, d = { id: '204' }
assert.deepEqual(mergeSearch([a, b], [c, d], [{ id: '202', stale: true }]), [a, c, b, d])
assert.deepEqual(mergeSearch([a, b], []), [a, b])
assert.deepEqual(mergeSearch([], [c, c, d]), [c, d])
if (process.argv.includes('--large')) {
  const started = performance.now()
  const rows = Array.from({ length: 100000 }, (_, i) =>
    makeEntry('Track ' + i, 'User ' + (i % 1350), 'Album ' + (i % 2000)),
  )
  rows.push(makeEntry('Кино', 'Тест', 'Лето'))
  const queried = performance.now()
  for (const q of ['кино', 'rbyj', 'kino', 'книо', 'киоп', 'Track 99563', 'User 735']) {
    const start = performance.now()
    const hits = collectTop(rows, searchTerms(q))
    if (q === 'Track 99563') assert.equal(hits[0].i, 99563)
    if (['кино', 'rbyj', 'kino', 'книо'].includes(q)) assert.equal(hits[0].i, 100000)
    assert.ok(hits.length <= 8)
    console.log(q, 'query ms', Math.round(performance.now() - start))
  }
  console.log(
    '100001 rows, build ms',
    Math.round(queried - started),
    'heap MiB',
    Math.round(process.memoryUsage().heapUsed / 2 ** 20),
  )
}
console.log('PASS command search, language, rank, one edit, private links and combined history and results')
for (const value of [
  'Cookie: key=placeholder',
  'Bearer placeholder',
  'sessionid=placeholder',
  'api_key=placeholder',
  'Authorization: Basic placeholder',
  'signature=test',
  'ПАРОЛЬ=test',
  'x — apiKey: value',
  'Set-Cookie: x=1',
  'ａｐｉ＿ｋｅｙ＝sample',
  'sessi\u200bonId=123',
]) {
  assert.equal(sensitiveText(value), true)
  assert.deepEqual(updateHistory([], value), [])
  assert.deepEqual(recentQueries([{ source: 'Все', text: value }]), [])
}
for (const value of ['AC/DC', 'Rock & Roll', 'Cookie', 'Key to the City', 'Basic Instinct', 'Password']) {
  assert.equal(sensitiveText(value), false)
}

for (const [source, url] of [
  ['spotify', 'https://open.spotify.com/intl-ru/playlist/ABcd?si=discard'],
  ['apple', 'https://music.apple.com/us/playlist/name/pl.u-123'],
  ['youtube', 'https://www.youtube.com/watch?v=abc&list=PL_sample'],
  ['vk', 'https://vk.ru/audio_playlist-12_21'],
  ['yandex', 'https://music.yandex.ru/users/sample/playlists/999'],
]) {
  assert.equal(playlistFileSource(url), source)
  assert.ok(sensitiveText(url))
}
for (const url of [
  'https://music.youtube.com/playlist?list=',
  'https://vk.ru.evil.invalid/audio_playlist-12_21',
  'https://open.spotify.com@external.invalid/playlist/x',
  'https://sample@open.spotify.com/playlist/y',
  'https://music.apple.com/us/album/123',
  'file:///playlist',
  'https://open.spotify.com/playlist/a\nhttps://open.spotify.com/playlist/b',
  'unknown',
  123,
]) assert.equal(playlistFileSource(url), undefined)
