import assert from 'node:assert/strict'
import { dayBounds } from '../src/insights.mjs'
import { summary } from '../src/library.mjs'
import { periodBounds, periods, replayCard, replaySummary, replayYears } from '../src/replay.mjs'
import { drawReplay, replayPNG, maxBytes, posterHeight, posterWidth } from '../src/replayCanvas.mjs'
import { selectLanguage, tr } from '../src/uiText.mjs'

// Only affects this isolated process. Includes both the short and long local day.
process.env.TZ = 'America/New_York'
const at = (month, day, hour = 0, year = 2024) => +new Date(year, month - 1, day, hour)
const now = at(1, 5, 9, 2025)
const today = dayBounds(now).from
const selection = { today, period: 'Год', year: 2024 }
const row = (at, title = 'SECRET', extra = {}) => ({ artist: 'HIDDEN', title, at, ...extra })
const rows = [
  row(at(1, 1, 0, 2025)),
  row(at(1, 1, 0, 2025) - 1),
  row(at(2, 29), 'SECRET 2'),
  row(at(2, 28), 'secret 2', { skipped: true }),
  row(at(3, 1), 'SECRET 2'),
  row(at(1, 1), 'SECRET', { path: 'PRIVATE', username: 'USER', seconds: 12345 }),
  row(at(1, 1) - 1),
  row(now),
  row(now + 1),
  row(at(1, 1, 0, 2027)),
  row(at(1, 1, 0, 2019), 'failed', { failed: true }),
  row(NaN),
]
const report = replaySummary(rows, selection, now)
assert.deepEqual(report.bounds, { from: at(1, 1), to: at(1, 1, 0, 2025) })
assert.equal(report.label, '2024')
assert.equal(report.starts, 5)
assert.equal(report.distinct, 2)
assert.equal(report.days, 5)
assert.equal(report.streak, 3)
assert.equal(report.hours[0], 4)
assert.equal(report.hours[23], 1)
assert.deepEqual(replayYears(rows, now), [2025, 2024, 2023])
assert.deepEqual(replayYears([], now), [2025])
assert.equal(report.starts, summary(rows, report.bounds.from, report.bounds.to).total)
assert.equal(report.distinct, summary(rows, report.bounds.from, report.bounds.to).distinct)
assert.equal(replaySummary(rows, { ...selection, period: 'Всё' }, now).starts, 8)
assert.equal(replaySummary(rows, { ...selection, period: 'Сегодня' }, now).starts, 1)
assert.equal(replaySummary(rows, { ...selection, period: 'Месяц' }, now).starts, 2)
assert.equal(replaySummary(rows, { ...selection, period: 'Неделя' }, now).starts, 3)
assert.equal(replaySummary(rows, { ...selection, selected: at(2, 29) }, now).starts, 1)
assert.equal(replaySummary(rows, { ...selection, year: 2025 }, now).bounds.to, now + 1)
assert.equal(periodBounds({ period: 'Неделя', today }).from, at(12, 30))
for (const [month, day, hours] of [
  [3, 10, 23],
  [11, 3, 25],
]) {
  const { from, to } = dayBounds(at(month, day))
  assert.equal((to - from) / 3600000, hours)
  const across = [row(to), row(from), row(from), row(from - 1)]
  assert.equal(replaySummary(across, selection, now).streak, 3)
  assert.equal(replaySummary(across, { ...selection, selected: from }, now).starts, 2)
}
assert.equal(replayCard(replaySummary([], selection, now), { ms: 1 }), null)
assert.equal(replayCard(report, { ms: 0 }).headline, '5')
assert.equal(replayCard(report, { ms: -1 }).headline, '5')
assert.equal(replayCard(report, { ms: 999 }).headline, '< 1 с')
assert.equal(replayCard(report, { ms: 59999 }).headline, '59 с')
assert.equal(replayCard(report, { ms: 120001 }).headline, '2 мин')
assert.equal(replayCard(report).peak, 'Пик в 00:00')
const tied = replaySummary([row(at(2, 1, 6)), row(at(2, 1, 7))], selection, now)
assert.match(replayCard(tied).peak, /2$/)
const full = replaySummary(Array(12000).fill(rows[2]), selection, now)
assert.equal(full.starts, 12000)
assert.equal(full.streak, 1)
assert.match(replayCard(full).footer, /12 000/)
assert.doesNotMatch(JSON.stringify(report), /SECRET|PRIVATE|USER|HIDDEN|12345/)

const labels = [],
  fills = []
const painter = {
  createRadialGradient: () => ({ addColorStop() {} }),
  createLinearGradient: () => ({ addColorStop() {} }),
  createConicGradient: () => ({ addColorStop() {} }),
  save() {},
  restore() {},
  translate() {},
  scale() {},
  fill() {},
  roundRect() {},
  moveTo() {},
  lineTo() {},
  quadraticCurveTo() {},
  closePath() {},
  fillRect: (...args) => fills.push(args),
  fillText: (value) => labels.push(value),
  beginPath() {},
  arc() {},
  stroke() {},
}
drawReplay(painter, replayCard(report, { ms: 62000 }))
assert.deepEqual(fills[0], [0, 0, 1080, 1350])
assert.deepEqual([posterWidth, posterHeight], [1080, 1350])
assert(labels.includes('2024') && labels.includes('1 мин'))
assert(labels.includes('Запуски по часам'))
assert.doesNotMatch(labels.join(' '), /SECRET|PRIVATE|USER|HIDDEN|12345/)

// Changing language only changes labels. Stored period keys, time ranges and counters stay stable.
const periodReports = () => periods.map((period) => replaySummary(rows, { ...selection, period }, now))
const russian = periodReports()
assert.equal(russian[0].label, '05.01.2025')
selectLanguage('en')
assert.deepEqual(periods.map(tr), ['Today', 'Week', 'Month', 'Year', 'All'])
assert.deepEqual(periods, ['Сегодня', 'Неделя', 'Месяц', 'Год', 'Всё'])
const english = periodReports()
assert.deepEqual(
  english.map((item) => item.label),
  ['1/5/2025', '12/30/2024 — 1/5/2025', 'January 2025', '2024', 'All time'],
)
assert.equal(replaySummary(rows, { ...selection, selected: at(2, 29) }, now).label, '2/29/2024')
english.forEach((item, index) => assert.deepEqual({ ...item, label: russian[index].label }, russian[index]))
assert.equal(replayCard(full).headline, '12,000')
assert.match(replayCard(full).footer, /12,000/)
assert.equal(replayCard(report, { ms: 999 }).headline, '< 1 s')
assert.equal(replayCard(report, { ms: 59999 }).headline, '59 s')
assert.equal(replayCard(report, { ms: 60000 }).headline, '1 min')
assert.equal(replayCard(report).peak, 'Peak at 00:00')
assert.equal(replayCard(tied).peak, 'Hours at peak · 2')
labels.length = 0
drawReplay(painter, replayCard(english[2], { ms: 62000 }))
drawReplay(painter, replayCard(full))
assert(labels.includes('January 2025') && labels.includes('Playback time'))
assert(labels.includes('Plays by hour') && labels.includes('Unique tracks'))
assert.doesNotMatch(labels.join(' '), /[А-Яа-яЁё]|SECRET|PRIVATE|USER|HIDDEN|12345/)
selectLanguage('ru')
assert.deepEqual(periodReports(), russian)
assert.equal(replayCard(report).caption, 'Запуски треков')

const canvas = (blob) => ({
  toBlob(resolve, mime) {
    assert.equal(mime, 'image/png')
    resolve(blob)
  },
})
await assert.rejects(replayPNG(canvas(null)))
await assert.rejects(replayPNG(canvas({ type: 'image/png', size: maxBytes + 1 })))
await assert.rejects(replayPNG(canvas({ type: 'image/jpeg', size: 12 })))
const sample = new Uint8Array([1, 2, 3])
assert.deepEqual(await replayPNG(canvas(new Blob([sample], { type: 'image/png' }))), sample)
console.log(
  'PASS Replay local periods, DST, RU/EN labels, distinct tracks, limited history, times, privacy and PNG payload',
)
