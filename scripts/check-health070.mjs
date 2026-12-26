import assert from 'node:assert/strict'
import { emptyFileRule, indexFiles, missingTags, selectFiles, tagPatch, tagsOf } from '../src/fileRules.mjs'

const original = Object.freeze({
  id: 'local-a',
  file: 'a',
  title: 'Всё тихо',
  artist: 'Луна',
  album: 'Белая ночь',
  format: 'FLAC · Lossless',
  seconds: 180,
  cover: 'nm://app/files/a-art',
})
const track = (id, patch) => Object.freeze({ ...original, id: 'local-' + id, file: id, ...patch })
const untagged = track('b', {
  title: 'Track 01',
  titleFromFile: true,
  artist: 'Локальный файл',
  album: undefined,
  cover: '',
})
const copy = track('c', { title: 'Все — тихо', artist: '  ЛУНА ', cover: null, seconds: 205 })
const other = track('d', { artist: 'Солнце', seconds: 0 })
const input = Object.freeze([original, untagged, other, copy])
const index = await indexFiles(input)
const find = (rule) => selectFiles(index, { ...emptyFileRule, ...rule })
assert.deepEqual(find({}), input)
assert.deepEqual(find({ category: 'duplicates' }), [original, copy])
const unnamedCopy = { ...untagged, id: 'local-u2', file: 'u2' }
const anonymous = await indexFiles([
  untagged,
  unnamedCopy,
  { ...untagged, id: 'local-u3', file: 'u3', seconds: 99 },
])
assert.deepEqual(selectFiles(anonymous, { category: 'duplicates' }), [untagged, unnamedCopy])
assert.deepEqual(find({ category: 'artwork' }), [untagged, copy])
assert.deepEqual(find({ category: 'tags' }), [untagged])
assert.deepEqual(find({ query: 'всЕ лУНА тихо FLAC', duration: 3 }), [original])
assert.deepEqual(find({ query: 'Солнце', duration: 3 }), [])
assert.deepEqual(missingTags(untagged), ['title', 'artist', 'album'])
assert.deepEqual(tagPatch(untagged, tagsOf(untagged)), {})
const patch = tagPatch(untagged, { title: ' Север ', artist: 'Небо ', album: ' Ночь' })
assert.deepEqual(patch, { title: 'Север', artist: 'Небо', album: 'Ночь', titleFromFile: false })
const corrected = { ...untagged, ...patch }
assert.deepEqual(missingTags(corrected), [])
assert.equal(corrected.file, untagged.file)

const saved = JSON.parse(JSON.stringify({ ...emptyFileRule, query: 'Север Небо', duration: 3 }))
assert.deepEqual(find(saved), [])
const added = track('e', { title: 'Север', artist: 'Небо' })
const next = await indexFiles([...input, added])
assert.deepEqual(selectFiles(next, saved), [added])
const updated = await indexFiles([...input, { ...added, artist: 'Луна' }, corrected])
assert.deepEqual(selectFiles(updated, saved), [corrected])
const cancelled = new AbortController()
cancelled.abort()
assert.equal(await indexFiles(input, cancelled.signal), null)
assert.deepEqual(selectFiles(await indexFiles([]), emptyFileRule), [])

const many = Array.from({ length: 100000 }, (_, i) => ({
  id: 'local-' + i,
  title: 'Трек ' + i,
  artist: 'Тест',
}))
const large = await indexFiles(many)
assert.deepEqual(selectFiles(large, { ...emptyFileRule, query: '99999' }), [many.at(-1)])
assert.equal(large.duplicates.length, 0)
console.log(
  'PASS library checks, metadata edits, saved rules after additions and edits, cancellation, 100000 rows',
)
