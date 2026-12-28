import assert from 'node:assert/strict'
import { dayBounds, monthAt } from '../src/insights.mjs'
import { replaySummary, replayCard } from '../src/replay.mjs'
import { comparePeriod, recentMonth, replayMonths, monthKey } from '../src/replayStats.mjs'
import { selectLanguage } from '../src/uiText.mjs'

process.env.TZ = 'America/New_York'
const date = (y, m, d, h = 0, min = 0) => +new Date(y, m - 1, d, h, min)
const now = date(2025, 1, 5, 13, 30)
const today = dayBounds(now).from
const current = { period: 'Месяц', today }
const selected = { ...current, month: date(2024, 12, 1) }
const rows = [
  { title: 'Private', artist: 'Actor', at: now, eventId: 'n' },
  { title: 'Private', artist: 'Actor', at: date(2024, 12, 31, 23), eventId: 'a' },
  { title: 'Ghost', artist: 'Hidden', at: date(2024, 12, 10), failed: true },
  { title: 'Prior', artist: 'Old', at: date(2024, 11, 30) },
  { title: 'Upcoming', at: now + 1 },
]
const previous = replaySummary(rows, selected, now)
assert.deepEqual(previous.bounds, { from: date(2024, 12, 1), to: date(2025, 1, 1) })
assert.equal(previous.starts, 1)
assert.match(previous.label, /декабрь.*2024/)
assert.deepEqual(comparePeriod(selected, now), {
  partial: false,
  previous: { from: date(2024, 11, 1), to: date(2024, 12, 1) },
})
assert.deepEqual(comparePeriod(current, now), {
  partial: true,
  previous: { from: date(2024, 12, 1), to: date(2024, 12, 5, 13, 30) + 1 },
})
assert.deepEqual(comparePeriod({ period: 'Неделя', today }, now).previous, {
  from: date(2024, 12, 23), to: date(2024, 12, 29, 13, 30) + 1,
})
const march = date(2024, 3, 31, 11)
assert.equal(comparePeriod({ period: 'Месяц', today: dayBounds(march).from }, march).previous.to, date(2024, 3, 1))
const dst = comparePeriod({ period: 'Дата', selected: date(2024, 3, 11), today }, now)
assert.equal(dst.previous.to - dst.previous.from, 23 * 3600000)
assert.equal(comparePeriod({ period: 'Всё', today }, now).previous, null)
assert.equal(monthKey(date(2024, 12, 15)), '2024-12')
assert.deepEqual(replayMonths(rows, now), [date(2025, 1, 1), date(2024, 12, 1), date(2024, 11, 1)])
assert.equal(recentMonth(rows, now, {}), monthAt(now, -1))
for (const settings of [{ privateMode: true }, { replayMonthSeen: '2024-12' }, { replayMonthShown: '2024-12' }])
  assert.equal(recentMonth(rows, now, settings), null)
assert.equal(recentMonth(rows.filter((x) => x.eventId !== 'a'), now, {}), null)
console.log('PASS current and finished month, aligned previous ranges, DST, year change and private recap')

import { replayReport, rankRows } from '../src/replayStats.mjs'
import { createListening } from '../src/listening.mjs'
const history = [
  { title: 'X', artist: 'Silver', at: date(2024, 12, 31, 23), eventId: 'old' },
  { title: 'X', artist: 'Silver', at: date(2025, 1, 1, 2), eventId: 'a1' },
  { title: 'x', artist: 'SILVER', at: date(2025, 1, 2, 2), eventId: 'a2' },
  { title: 'Y', artist: 'Mist', at: date(2025, 1, 3, 10), eventId: 'b' },
  { title: 'No timer', artist: 'Third', at: date(2025, 1, 4, 12) },
  { title: 'No timer', artist: 'Third', at: date(2025, 1, 4, 14) },
  { title: 'Earlier', artist: 'Memory', at: date(2024, 12, 1, 8) },
  { title: 'Omit', artist: 'Error', at: now, failed: true },
]
const elapsed = {
  ms: 460000, previous: { ms: 60000 },
  events: [
    { id: 'old', ms: 5000 }, { id: 'a1', ms: 15000 }, { id: 'a2', ms: 20000 },
    { id: 'b', ms: 400000 }, { id: 'b', ms: 400000 }, { id: 'removed', ms: 20000 },
  ],
}
const activeSummary = replaySummary(history, current, now)
const report = replayReport(history, activeSummary, comparePeriod(current, now), elapsed, now)
assert.equal(report.current.artists, 3)
assert.equal(report.previous.artists, 1)
assert.equal(report.previous.starts, 1)
assert.equal(report.current.hours[2], 2)
assert.equal(report.previous.hours[8], 1)
assert.equal(report.current.ms, 460000)
assert.equal(report.previous.ms, 60000)
assert.equal(report.currentStreak, 5)
assert.equal(report.throughToday, false)
assert.equal(report.current.days, 4)
assert.equal(report.current.streak, 4)
assert.deepEqual(report.busyDays, [6])
assert.equal(report.unassignedMs, 20000)
assert.equal(rankRows(report.tracks, 'ms')[0].title, 'Y')
assert.equal(rankRows(report.artists, 'ms')[0].artist, 'Mist')
assert.equal(rankRows(report.tracks, 'starts')[0].ms, 40000)
assert.equal(rankRows(report.tracks, 'starts')[0].starts, 2)
assert(!JSON.stringify(replayCard(activeSummary, elapsed)).includes('Silver'))
const noTime = replayReport(history, activeSummary, comparePeriod(current, now), null, now)
assert.equal(noTime.current.ms, null)
assert.equal(noTime.previous.ms, null)
assert.equal(rankRows(noTime.tracks, 'ms').length, 0)
const late = replayReport(history, activeSummary, comparePeriod(current, now), elapsed, date(2025, 1, 6))
assert.equal(late.currentStreak, 0)
const activity = []
const listening = createListening((v) => activity.push(v), () => 10)
listening.begin('track', 'local')
const first = listening.currentId()
assert(first && Object.values(activity.at(-1).listening)[0].id === first)
listening.pause()
listening.resume()
assert.equal(listening.currentId(), first)
listening.end()
assert.equal(listening.currentId(), undefined)
console.log('PASS cross-year current streak, weekday, previous hours, measured time by event and private rankings')

import { prepareReplayCsv, csvName } from '../src/replayExport.mjs'
for (const text of ['=1+1', ' \t=HYPERLINK("test")', '-7+2', '+5', '@SUM(1)', '\u200f＋bad', '＝bad'])
  assert.equal(csvName(text), '—')
assert.equal(csvName('  A\r\n B  '), 'A B')
const malicious = {
  ...report,
  tracks: [
    { title: '=1+1', artist: 'Danger', starts: 3, ms: 10, path: 'Hidden' },
    { title: 'Private, "X"', artist: 'Silver', starts: 2, ms: 15000 },
  ],
}
for (const lang of ['ru', 'en']) {
  selectLanguage(lang)
  const plain = prepareReplayCsv(malicious, false)
  assert(plain.text.startsWith('\uFEFF'))
  assert(!/Private|Hidden|Silver|Danger|2025.*http/.test(plain.text))
  assert.equal(plain.names.length, 0)
  assert(plain.text.includes('"2025-01-01"'))
  assert(plain.text.includes('"2024-12-01"'))
  const named = prepareReplayCsv(malicious, true)
  assert(!/Hidden|=1\+1/.test(named.text))
  assert(named.text.includes('"Private, ""X"""'))
  assert(named.names.some((row) => row.title === '—' && row.artist === 'Danger'))
  assert(named.names.some((row) => row.title === 'Private, "X"'))
  assert(named.text.endsWith('\r\n'))
  assert.equal(named.redacted, true)
  if (lang === 'en') assert.doesNotMatch(named.text, /[А-Яа-яЁё]/)
}
assert.throws(() => prepareReplayCsv({ ...report, tracks: [{ title: 'x'.repeat(8388610), artist: 'A' }] }, true))
console.log('PASS RU/EN aggregate CSV, opt-in names, formula removal, quote escaping and size cap')
