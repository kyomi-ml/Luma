import assert from 'node:assert/strict'
import { personalLibrary, planTags } from '../src/fileTags.mjs'
import { createLocalCatalog } from '../src/localCatalog.mjs'

const files = Object.freeze(
  [1, 2, 1, 2].map((discNumber, i) =>
    Object.freeze({
      file: 'clip' + i,
      id: 'local-clip' + i,
      title: 'Track ' + i,
      album: 'Untitled',
      artist: 'Artist ' + i,
      albumArtist: 'Band',
      discNumber,
      trackNumber: 8,
      digest: String(i).repeat(64),
    }),
  ),
)
const initial = personalLibrary(files, {})
const draft = { album: ' Night ', year: '2026', albumArtist: 'Group', trackNumber: '1' }
const preview = planTags(initial.files, draft)
assert.deepEqual(
  preview.map(({ after }) => [after.album, after.year, after.discNumber, after.trackNumber]),
  [
    ['Night', 2026, 1, 1],
    ['Night', 2026, 2, 1],
    ['Night', 2026, 1, 2],
    ['Night', 2026, 2, 2],
  ],
)
assert.equal(preview[0].before.album, 'Untitled')
const persisted = JSON.parse(JSON.stringify(initial.save(preview)))
assert.deepEqual(persisted.clip0.patch, { album: 'Night', albumArtist: 'Group', year: 2026, trackNumber: 1 })
const edited = personalLibrary(files, persisted)
const catalog = createLocalCatalog(edited.files)
const cards = catalog.cards('albums')
assert.equal(cards.length, 1)
assert.deepEqual(
  catalog.page(cards[0]).tracks.map((t) => t.file),
  ['clip0', 'clip2', 'clip1', 'clip3'],
)
assert.equal(edited.source(edited.files[0]), files[0])
assert.deepEqual(edited.reconcile([], 'Night 2026'), files)
assert.deepEqual(edited.reconcile([0, 1, 2, 3], 'Untitled'), [])
assert.equal(personalLibrary(files, {}).files, files)
assert.deepEqual(planTags(edited.files, draft), [])
assert.throws(() => planTags(files, { discNumber: '0' }))
assert.throws(() => planTags(files, { year: '20x6' }))
assert.throws(() => planTags(files, { trackNumber: '9999' }))
assert.throws(() => planTags(files, { album: 'x'.repeat(257) }))
assert.throws(() => planTags([files[0], files[0]], draft))
const changed = [{ ...files[0], digest: 'f'.repeat(64) }, ...files.slice(1)]
assert.throws(() => personalLibrary(changed, {}).save(preview))
assert.equal(personalLibrary(changed, persisted).files[0].album, 'Untitled')
const hostile = personalLibrary(files, {
  clip0: { digest: files[0].digest, patch: { file: 'evil', id: 'evil', year: 2005 } },
})
assert.equal(hostile.files[0].file, 'clip0')
assert.equal(hostile.files[0].id, 'local-clip0')
assert.equal(hostile.files[0].year, 2005)
const many = Array.from({ length: 100000 }, (_, i) =>
  i ? { file: 'b' + i, id: 'local-b' + i, title: 'Track ' + i } : files[0],
)
const sparse = personalLibrary(many, persisted)
assert.deepEqual(sparse.reconcile([99999], 'Track 99999'), [many[99999]])
assert.deepEqual(sparse.reconcile([], 'Night'), [files[0]])
console.log(
  'PASS profile-only file tags, multidisc catalog order, validation, stale rows and indexed search at 100k files',
)
