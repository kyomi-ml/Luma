import assert from 'node:assert/strict'
import { createPlaylistIndex, importQuery, matchCandidates, matchPlaylist } from '../src/playlistMatch.mjs'
import { group, planBatch, resolveBatch } from '../src/playlistTransferModel.mjs'

const row = { title: 'Ёлки, в декабре', artist: 'Спектр', duration: 183, album: 'Свет' }
const a = Object.freeze({
  id: 'local-abc',
  file: 'abc',
  title: '  елки — в ДЕКАБРЕ ',
  artist: 'СПЕКТР',
  album: 'Свет',
  seconds: 182.3,
})
const b = { ...a, id: '42', file: undefined, album: 'Сборник', seconds: 183 }
const same = { ...b, id: '43', album: 'Свет' }
const live = { ...a, id: '44', title: 'Ёлки в декабре (Live)' }
const long = { ...a, id: '45', seconds: 232 }
const wrong = { ...a, id: '46', artist: 'Радио' }
const missing = { ...a, id: '47', artist: 'Локальный файл' }
const guest = { id: '48', title: 'Signal', artist: 'Miró, Blue', seconds: 194 }
const tracks = Object.freeze([
  long,
  live,
  wrong,
  missing,
  a,
  b,
  guest,
  a,
  { ...a },
  null,
  {},
  { ...same, unavailable: true },
])
const index = await createPlaylistIndex(tracks)

for (const match of [index.match, (r) => matchCandidates(r, tracks)]) {
  const result = match(row)
  assert.equal(result.track, a)
  assert.equal(result.candidates[0], a)
  assert.equal(result.candidates.filter((t) => t.id === a.id).length, 1)
  assert(result.candidates.every((t) => tracks.includes(t) && !t.unavailable))
  assert.equal(match({ ...row, album: '' }).track, null, 'different releases are ambiguous')
  assert.equal(match({ ...row, album: '', duration: 231 }).track, long)
  assert.equal(match({ ...row, title: 'Елки в декабре [Live]' }).track, live)
  assert.equal(match({ title: 'Signal (feat. Blue)', artist: 'Miro' }).track, guest)
  assert.equal(match({ title: 'Signal', artist: 'MIRÓ & Blue' }).track, guest)
  assert.equal(match({ title: row.title }).track, null)
  assert.equal(match({ ...row, artist: 'Неизвестный исполнитель' }).track, null)
  assert.equal(match({ ...row, artist: 'Никто' }).track, null)
  const typo = match({ ...row, title: 'Ёлки в декабое' })
  assert.equal(typo.track, null)
  assert(typo.candidates.includes(a))
  for (const empty of [null, {}, { reference: '123' }, { title: '', artist: 'Спектр' }, { title: 123 }])
    assert.deepEqual(match(empty), { track: null, candidates: [] })
}
assert.equal(matchCandidates(row, [a, same]).track, null)
assert.equal(matchCandidates({ ...row, artist: '' }, [a]).track, null)
assert.equal(matchCandidates(row, [long]).track, null)
assert.equal(matchCandidates(row, [b]).track, null, 'album conflict needs confirmation')
assert.equal(matchCandidates(row, [live]).track, null)
assert.equal(matchCandidates(row, [{ ...a, version: 'Remix' }]).track, null)

const song = { title: 'Signal', artist: 'Field', duration: 183 }
const explicit = { id: 'explicit', ...song, seconds: 183, explicit: true }
const censored = { ...explicit, id: 'clean', explicit: false }
const studio = { ...song, id: 'studio', seconds: 183, version: 'Studio' }
const concert = { ...song, id: 'live', seconds: 183, live: true }
const unmarked = { ...song, id: 'plain', seconds: 183 }
for (const [source, other] of [
  [{ ...song, explicit: true }, censored],
  [{ ...song, explicit: false }, explicit],
  [{ ...song, explicit: false }, unmarked],
  [song, explicit],
  [{ ...song, live: true }, studio],
  [{ ...song, live: false }, concert],
  [{ ...song, title: 'Signal (Clean)' }, explicit],
  [{ ...song, title: 'Signal (Live)' }, studio],
  [{ ...song, title: 'Signal (Clean)', explicit: true }, censored],
  [{ ...song, editionConflict: true }, unmarked],
]) {
  const one = await createPlaylistIndex([other])
  for (const result of [one.match(source), matchCandidates(source, [other])]) {
    assert.equal(result.track, null, 'different or uncertain versions need manual review')
    assert.deepEqual(result.candidates, [other])
    assert.equal(group(result), 'review')
  }
}
const editions = [censored, explicit, studio, concert]
const editionIndex = await createPlaylistIndex(editions)
for (const match of [editionIndex.match, (r) => matchCandidates(r, editions)]) {
  assert.equal(match(song).track, null)
  assert.equal(match({ ...song, explicit: true }).track, explicit)
  assert.equal(match({ ...song, explicit: false }).track, censored)
  assert.equal(match({ ...song, title: 'Signal (Explicit)' }).track, explicit)
  assert.equal(match({ ...song, title: 'Signal [Clean]' }).track, censored)
  assert.equal(match({ ...song, title: 'Signal (без цензуры)' }).track, explicit)
  assert.equal(match({ ...song, version: 'Live' }).track, concert)
  assert.equal(match({ ...song, live: false }).track, studio)
  assert.equal(match({ ...song, title: 'Signal (Live at Hall)' }).track, null)
}
assert.deepEqual(editionIndex.search('Signal Live'), [concert])
assert.deepEqual(editionIndex.search('Signal Studio'), [studio])
assert.deepEqual(editionIndex.search('Field Clean'), [censored])
assert.equal(matchCandidates({ ...song, title: 'Stay Clean' }, [{ ...censored, title: 'Stay' }]).track, null)
assert.equal(matchCandidates(song, [{ ...unmarked, version: 'Acoustic' }]).track, null)
assert.equal(matchCandidates({ ...song, live: false }, [{ ...explicit, live: false }]).track, null)

// Equal search phrases still need a separate decision for each input row,
// including the indexed batch path used when a phrase occurs over ten times.
for (const size of [2, 12]) {
  const inputs = Array.from({ length: size }, (_, i) => ({
    row: { ...song, query: importQuery(song), explicit: i % 2 === 0 },
    candidates: [],
    track: null,
  }))
  const confirmed = { ...inputs[0], track: censored }
  inputs.push(confirmed)
  const { groups } = planBatch(inputs)
  assert.equal(groups.length, 1)
  const partial = await resolveBatch(inputs, groups[0].indices, [explicit], 1)
  for (let i = 0; i < size; i++) assert.equal(group(partial[i]), i % 2 === 0 ? 'ready' : 'review')
  const complete = await resolveBatch(inputs, groups[0].indices, [censored, explicit], 2)
  for (let i = 0; i < size; i++) assert.equal(complete[i].track, i % 2 === 0 ? explicit : censored)
  assert.equal(complete.at(-1), confirmed)
}
console.log('PASS explicit, clean, studio and live editions, manual review and independent batch decisions')
assert.equal(matchCandidates(row, [{ ...a, unavailable: true }]).candidates.length, 0)
assert.equal(matchCandidates(row, [{ ...a, id: '' }]).track, null)
assert.equal(matchCandidates(row, [{ ...a, id: ' ' }]).track, null)
assert.equal(matchCandidates(row, [{ ...a, id: {} }]).track, null)
assert.equal(
  matchCandidates(row, [
    { ...a, id: '54' },
    { ...a, id: 54 },
  ]).candidates.length,
  1,
)
assert.equal(matchCandidates(row, [{ ...a, title: 'Без названия' }]).track, null)
assert.equal(matchCandidates(row, [{ ...a, artist: 'Локальный файл' }]).track, null)
assert.deepEqual(index.search(''), [])
assert.deepEqual(index.search('сборн спектр'), [b])
assert.deepEqual(index.search('miro sig'), [guest])
assert(index.search('дек ёл').includes(a))
assert.deepEqual(index.search('ничего нет'), [])
assert.deepEqual(
  (await matchPlaylist(index, [row, {}, row])).map((r) => r.track),
  [a, null, a],
)
const common = Array.from({ length: 300 }, (_, i) => ({ id: String(i), title: 'Intro', artist: 'Band ' + i }))
const intro = { id: 'single', title: 'In', artist: 'Band' }
const titles = await createPlaylistIndex([...common, intro])
for (const entry of common) assert.equal(titles.match(entry).track, entry)
assert.equal(titles.match({ title: 'Intro' }).track, null)
assert.equal(titles.search('in')[0], intro, 'an exact title must not be hidden behind broader prefix hits')
assert.equal(matchCandidates({ title: 'Siganl', artist: 'Miró' }, [guest]).candidates[0], guest)
assert.equal(index.match({ title: 'Siganl' }).candidates[0], guest)
assert.equal(index.match({ title: 'Siganl' }).track, null)
const band = { id: 'group', artist: 'AC/DC', title: 'Part: Finale' }
assert.equal(matchCandidates({ title: 'Part — Finale', artist: 'AC DC' }, [band]).track, band)

assert.equal(importQuery({ ...row, reference: 'private-id', album: '/tmp/album' }), 'Спектр Ёлки, в декабре')
assert.equal(importQuery({ title: '  Поиск   вручную  ', artist: '' }), 'Поиск вручную')
assert.equal(importQuery({ title: 'Утро', artist: 'Локальный файл' }), 'Утро')
assert.equal(importQuery({ title: 'Mercury', artist: 'A$AP' }), 'A$AP Mercury')
assert.equal(importQuery({ title: 'Часть: Финал', artist: 'Студия' }), 'Студия Часть Финал')
assert.equal(importQuery({ title: 'private', artist: 'Bearer' }), '')
assert.equal(importQuery({ title: 'Spotify: track: abc' }), '')
assert.equal(importQuery({ title: 'File: private' }), '')
for (const invalid of [
  null,
  {},
  { title: '' },
  { reference: 'abc123' },
  { title: 'Без названия' },
  { title: 'ExactId', reference: 'ExactId' },
  { title: 'x'.repeat(251) },
])
  assert.equal(importQuery(invalid), '')
for (const unsafe of [
  'https://example.test/track/1?access_token=secret',
  'Звук www.example.test',
  'C:\\Users\\owner\\Music\\secret.flac',
  '../local/song',
  '/home/song',
  '//server/share',
  'file:///private',
  'spotify:track:abc',
  'my.track.mp3',
  'demo%2Fprivate',
  '123456789',
  'b1b8c179-b136-4d7b-bb65-c03293ed1241',
  'A3Ud5Fx11a0',
  '7u03Rcbv91xroPEdhZXvCt',
  'wNCEeXragQx',
  'local-123',
  'id 81122',
  'ключ пароль abc',
  'sessionid abc',
  'refresh-token abc',
  'api key abc',
  'token abcd',
  'cookie xyz',
  'signature abc',
  'Authorization: Bearer abc',
  'access_token=abc',
  'Bearer abc123',
  'demo@example.test',
  'song\nsecret',
  'https：／／host',
  'Song\u200btoken=abc',
  'Secret ?api_key=xyz',
]) {
  assert.equal(importQuery({ title: unsafe }), '', unsafe)
  assert.equal(importQuery({ title: 'Свет', artist: unsafe }), '', unsafe)
}

for (const run of [
  (opts) => createPlaylistIndex(tracks, opts),
  (opts) => matchPlaylist(index, [row], opts),
]) {
  const controller = new AbortController()
  controller.abort()
  await assert.rejects(run({ signal: controller.signal }), { name: 'AbortError' })
}
const progress = []
await matchPlaylist(index, [], { onProgress: (done, total) => progress.push([done, total]) })
assert.deepEqual(progress, [[0, 0]])
console.log(
  'PASS playlist identities, editions, durations, ambiguous and missing metadata, manual lookup and safe queries',
)

// Keep the full-size import separate from the small correctness checks.
if (process.argv.includes('--large')) {
  const many = Array.from({ length: 100000 }, (_, i) => ({
    id: 'local-' + i,
    file: 'key-' + i,
    title: 'Запись ' + i,
    artist: 'Исполнитель ' + (i % 200),
    album: 'Диск ' + (i % 1500),
    seconds: 155 + (i % 40),
  }))
  const rows = Array.from({ length: 50000 }, (_, i) => {
    const track = many[many.length - 1 - i * 2]
    return { title: track.title, artist: track.artist, duration: track.seconds }
  })
  const measure = async (label, total, run) => {
    let ticks = 0,
      last = -1
    const timer = setInterval(() => ticks++, 1)
    const start = performance.now()
    const result = await run({
      onProgress(done, count) {
        assert.equal(count, total)
        assert(done > last && done <= count)
        last = done
      },
    })
    clearInterval(timer)
    assert.equal(last, total)
    assert(ticks > 0, 'long imports must yield to user input')
    console.log(label, Math.round(performance.now() - start), 'ms, timer ticks', ticks)
    return result
  }
  const big = await measure('Index 100k', many.length, (opts) => createPlaylistIndex(many, opts))
  const results = await measure('Match 50k', rows.length, (opts) => matchPlaylist(big, rows, opts))
  assert(results.every((r, i) => r.track === many[many.length - 1 - i * 2]))
  assert.deepEqual(big.search('Запись 99999'), [many.at(-1)])
  assert.equal(big.search('Исполнитель').length, 30)
  for (const run of [(opts) => createPlaylistIndex(many, opts), (opts) => matchPlaylist(big, rows, opts)]) {
    const controller = new AbortController()
    let stoppedAt = 0
    await assert.rejects(
      run({
        signal: controller.signal,
        onProgress(done, total) {
          if (done > 0 && done < total) {
            stoppedAt = done
            controller.abort()
          }
        },
      }),
      { name: 'AbortError' },
    )
    assert(stoppedAt > 0)
  }
  const duplicates = await createPlaylistIndex(many.slice(0, 5000).map((t) => ({ ...a, id: t.id })))
  const ambiguous = await measure('Repeated title 50k', rows.length, (opts) =>
    matchPlaylist(duplicates, Array(rows.length).fill(row), opts),
  )
  assert(ambiguous.every((r) => r.track === null && r.candidates.length === 8))
  console.log('PASS bounded matches, order, progress and cancellation in both phases')
}
