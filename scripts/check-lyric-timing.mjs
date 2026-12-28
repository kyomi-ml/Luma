// Artificial labels and timing fixtures only.
import assert from 'node:assert/strict'
import {
  clockValue,
  decodeChapters,
  lrcTime,
  lyricBytes,
  lyricDocument,
  lyricMoment,
  maxLyricBytes,
  readLyricBytes,
  serializeLyrics,
  trackChapters,
} from '../src/lyricTiming.mjs'
import { lyricHistory, stampLyric, stampTarget, startHistory } from '../src/lyricEditing.mjs'
import { tagChapters } from '../desktop/folders.mjs'

const source = [
  '[ti:Fixture]',
  '[length:01:02.500]',
  '[offset:+250]',
  '[Part A]',
  '[00:01.250][00:11.250]<00:01.250>Item <00:02.000>one<00:03.250>',
  '[00:04.25]Item two',
  '[00:20][Chorus]',
  '[00:21]Item three',
].join('\r\n')
const doc = lyricDocument(source)
assert.deepEqual(doc.issues, [])
assert.equal(doc.length, 62.5)
assert.equal(doc.offset, 250)
assert.deepEqual(
  doc.timed.map((r) => r.time),
  [1, 4, 11, 20.75],
)
assert.deepEqual(
  doc.timed.map((r) => r.text),
  ['Item one', 'Item two', 'Item one', 'Item three'],
)
assert.deepEqual(
  doc.sections.map((r) => r.jump),
  [1, 19.75],
)
assert.equal(lyricMoment(doc, 0).index, -1)
assert.equal(lyricMoment(doc, 1).word, 0)
assert.equal(lyricMoment(doc, 1.76).word, 1)
assert.equal(lyricMoment(doc, 11.751).word, 1)
assert.equal(lyricMoment(doc, 11.751).update, 13)
assert.equal(lyricMoment(doc, 18).count, 3)
assert.equal(lyricMoment(doc, 21).count, 0)
const shifted = lyricDocument(source, { shift: 250 })
assert.equal(shifted.timed[0].time, 1.25)
const stretched = lyricDocument(source, { scale: 2 })
assert.equal(stretched.timed[2].words[1].time, 23.5)
assert.equal(stretched.timed.at(-1).time, 41.5)
const enhanced = serializeLyrics(stretched)
assert.equal(lyricDocument(enhanced).timed[2].words[1].time, 23.5)
const regular = serializeLyrics(stretched, false)
assert(!regular.includes('<'))
assert.equal(lyricDocument(regular).timed[2].text, 'Item one')
console.log('PASS LRC tags, repeats, offsets, section jumps, word timing, countdown and both export forms')

const invalid = lyricDocument('[00:..]X\n[00:20]A\n[00:01]<00:03>C <00:02>D', { duration: 15 })
assert.deepEqual(
  invalid.issues.map((v) => v.code),
  ['invalid', 'late', 'order', 'wordOrder'],
)
assert.equal(invalid.rows[0].time, undefined)
assert.equal(invalid.rows[0].text, '[00:..]X')
assert.deepEqual(
  invalid.timed.map((r) => r.time),
  [1, 20],
)
assert.equal(lyricDocument('[offset:1000]\n[00:00]Item').issues[0].code, 'early')
assert.equal(lyricDocument('[00:01]Item <00:05>one\n[00:03]Two').issues[0].code, 'overlap')
assert.equal(lyricDocument('[00:00]'.repeat(65) + 'Item').limited, true)
assert.equal(lyricDocument('x\n'.repeat(8200)).limited, true)
assert.equal(lyricDocument('A'.repeat(maxLyricBytes + 1)).limited, true)
assert.equal(lyricBytes('Я'), 2)
assert.throws(() => readLyricBytes([0, 5]), /encoding/)
assert.throws(() => readLyricBytes([0xff, 0xff]), /encoding/)
assert.equal(readLyricBytes(Buffer.from('\uFEFFТекст\r\n', 'utf16le')), 'Текст\n')
for (const value of ['00:..', '00:1.2.3', '00:60', '12:62:12', '-1:00', '1:01!'])
  assert.equal(clockValue(value), null)
assert.equal(clockValue('1:02:03.45'), 3723.45)
assert.equal(lrcTime(59.9998), '01:00.000')
console.log('PASS static malformed text, invalid order, overlap, duration, Unicode, expansion and byte limits')

const initial = '[offset:+250]\n[Verse 1]\nFirst second\n\nOther'
let history = startHistory(initial)
function mark(mode, at) {
  const { text, cursor } = history.now
  const target = stampTarget(text, cursor, mode)
  const next = stampLyric(text, target, mode, at, 250)
  history = lyricHistory(history, { type: 'change', next })
}
mark('word', 2)
mark('word', 3)
mark('line', 7)
assert.equal(stampTarget(history.now.text, history.now.cursor, 'line'), null)
const entered = lyricDocument(history.now.text)
assert.deepEqual(
  entered.timed.map((row) => row.time),
  [2, 7],
)
assert.equal(entered.timed[0].words[1].time, 3)
const changed = history.now.text
history = lyricHistory(history, { type: 'undo' })
assert.equal(lyricDocument(history.now.text).timed.length, 1)
history = lyricHistory(history, { type: 'redo' })
assert.equal(history.now.text, changed)
history = lyricHistory(history, { type: 'cursor', cursor: { line: 2, word: 0 } })
mark('line', 4)
assert.equal(lyricDocument(history.now.text).timed[0].words[1].time, 5)
console.log('PASS line and word taps, precise clock, history, undo, redo and moving a marked line')

const chapters = '00:01 First\n[01:02] Second\n1:02:03.25 · Long\n00:01 Duplicate\n12:61 Invalid\nPlain'
assert.deepEqual(
  decodeChapters(chapters).map((r) => r.time),
  [1, 62, 3723.25],
)
assert.equal(decodeChapters(chapters, 60).length, 1)
assert.deepEqual(trackChapters({ description: chapters }, '00:02 Override'), [{ time: 2, title: 'Override' }])
const extracted = tagChapters({
  comment: [{ text: 'Private note\n00:00 Part 1\n00:55 Part 2\n01:00 https://invalid.example' }],
})
assert.deepEqual(extracted, [
  { time: 0, title: 'Part 1' },
  { time: 55, title: 'Part 2' },
])
assert.deepEqual(trackChapters({ chapters: extracted }), extracted)
assert.equal(tagChapters({ description: 'A'.repeat(65536) + '\n00:01 ignored' }).length, 0)
assert.equal(tagChapters({ comment: Array.from({ length: 80 }, (_, i) => i + ':00 Item') }).length, 64)
assert.equal(decodeChapters(Array.from({ length: 600 }, (_, i) => i + ':00 Item').join('\n')).length, 512)
console.log('PASS bounded local chapter extraction, duplicate markers, private comment stripping and overrides')
