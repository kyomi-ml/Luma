import { dayBounds, monthAt } from './insights.mjs'
import { periodBounds, validStart } from './replay.mjs'
import { uiLocale } from './uiText.mjs'
import { fingerprint, normalize } from './library.mjs'

export const replayText = (ru, en) => uiLocale() === 'en-US' ? en : ru
export const monthLabel = (at) => new Date(at).toLocaleDateString(uiLocale(), { month: 'long', year: 'numeric' })
export function monthKey(at) {
  const d = new Date(at)
  return d.getFullYear() + '-' + String(d.getMonth() + 1).padStart(2, '0')
}

export function replayMonths(journal, now) {
  const months = new Set([monthAt(now)])
  for (const row of journal) if (validStart(row, now)) months.add(monthAt(row.at))
  return [...months].sort((a, b) => b - a)
}

export function recentMonth(journal, now, settings) {
  const from = monthAt(now, -1)
  const to = monthAt(now)
  const key = monthKey(from)
  if (settings.privateMode || settings.replayMonthSeen === key || settings.replayMonthShown === key) return null
  return journal.some((r) => validStart(r, now) && r.at >= from && r.at < to) ? from : null
}

function shiftDays(at, days) {
  const date = new Date(at)
  date.setDate(date.getDate() + days)
  return +date
}

// Compare a partial period with the same local calendar prefix. A calendar
// day can be 23 or 25 hours. Never subtract fixed milliseconds to change days.
export function comparePeriod(selection, now) {
  const { period, today } = selection
  const { from } = periodBounds(selection)
  if (period === 'Всё') return { partial: false, previous: null }
  const end = period === 'Год' ? +new Date(selection.year + 1, 0, 1)
    : period === 'Месяц' ? monthAt(from, 1) : dayBounds(period === 'Неделя' ? today : from).to
  const partial = now + 1 < end
  const year = period === 'Год'
  const month = period === 'Месяц'
  const days = period === 'Неделя' ? 7 : 1
  const start = year ? +new Date(selection.year - 1, 0, 1) : month ? monthAt(from, -1) : shiftDays(from, -days)
  let to = from
  if (partial) {
    if (year || month) {
      const current = new Date(now)
      const reference = new Date(start)
      if (year) reference.setMonth(current.getMonth())
      const cutoff = monthAt(+reference, 1)
      reference.setDate(current.getDate())
      reference.setHours(current.getHours(), current.getMinutes(), current.getSeconds(), current.getMilliseconds())
      to = Math.min(+reference + 1, cutoff)
    } else to = shiftDays(now, -days) + 1
  }
  return { partial, previous: start >= 0 && start < to ? { from: start, to: Math.min(from, to) } : null }
}

const measuredTime = (ms) => Number.isSafeInteger(ms) && ms > 0 ? ms : null
const text = (value) => typeof value === 'string' ? value.trim() : ''
const inPeriod = (at, bounds) => bounds && at >= bounds.from && at < bounds.to

function register(map, id, row) {
  if (!map.has(id)) map.set(id, { ...row, starts: 0, ms: 0 })
  return map.get(id)
}

export function replayReport(journal, summary, comparison, measurement, now) {
  const events = new Map(), legacy = new Map(), stamps = new Map()
  const tracks = new Map(), artists = new Map(), beforeArtists = new Set(), days = new Set()
  const weekdays = Array(7).fill(0)
  const previous = comparison.previous && {
    bounds: comparison.previous, starts: 0, artists: 0, hours: Array(24).fill(0),
    ms: measuredTime(measurement?.previous?.ms),
  }
  function add(row, key, amount) {
    const artist = text(row.artist), title = text(row.title)
    if (artist) register(artists, normalize(artist) || artist, { artist })[key] += amount
    if (title) register(tracks, fingerprint({ artist, title }), { artist, title })[key] += amount
  }
  for (const row of journal) {
    if (!validStart(row, now)) continue
    days.add(dayBounds(row.at).from)
    const eventId = text(row.eventId)
    if (eventId) events.set(eventId, events.has(eventId) ? null : row)
    legacy.set(row.at, legacy.has(row.at) || eventId ? null : row)
    if (inPeriod(row.at, summary.bounds)) {
      add(row, 'starts', 1)
      weekdays[new Date(row.at).getDay()]++
    } else if (inPeriod(row.at, comparison.previous)) {
      previous.starts++
      previous.hours[new Date(row.at).getHours()]++
      const artist = text(row.artist)
      if (artist) beforeArtists.add(normalize(artist) || artist)
    }
  }
  if (previous) previous.artists = beforeArtists.size
  const current = {
    ...summary, artists: artists.size, ms: measuredTime(measurement?.ms),
  }
  // Old journals do not always contain the launch UUID. Only fall back to
  // an exact, unique millisecond in both sources. Never match by proximity.
  const intervals = Array.isArray(measurement?.events) ? measurement.events.slice(0, 12000) : []
  const used = new Set()
  for (const event of intervals)
    if (Number.isSafeInteger(event?.at)) stamps.set(event.at, (stamps.get(event.at) ?? 0) + 1)
  let assigned = 0, legacyMatches = 0
  for (const event of intervals) {
    const id = text(event?.id)
    const ms = measuredTime(event?.ms)
    if (!id || !ms || used.has(id) || assigned + ms > current.ms) continue
    used.add(id)
    const exactStamp = stamps.get(event.at) === 1 && legacy.get(event.at)
    const row = events.has(id) ? events.get(id) : exactStamp
    if (!row || !text(row.title)) continue
    if (!row.eventId) legacyMatches++
    add(row, 'ms', ms)
    assigned += ms
  }
  // Today is still open. Keep yesterday's streak until the next midnight.
  const today = dayBounds(now).from
  const throughToday = days.has(today)
  let at = throughToday ? today : shiftDays(today, -1), currentStreak = 0
  while (days.has(at)) {
    currentStreak++
    at = shiftDays(at, -1)
  }
  const max = Math.max(...weekdays)
  const busyDays = weekdays.flatMap((n, i) => n > 0 && n === max ? [i] : [])
  return {
    partial: comparison.partial, current, previous, weekdays, busyDays, currentStreak, throughToday,
    tracks: [...tracks.values()], artists: [...artists.values()], legacyMatches,
    unassignedMs: current.ms ? current.ms - assigned : 0,
  }
}

export function rankRows(rows, order) {
  const key = order === 'ms' ? 'ms' : 'starts'
  const other = key === 'ms' ? 'starts' : 'ms'
  const collator = new Intl.Collator(uiLocale(), { numeric: true, sensitivity: 'base' })
  return rows.filter((entry) => entry[key] > 0).sort((a, b) =>
    b[key] - a[key] || b[other] - a[other] || collator.compare(a.artist, b.artist) ||
    collator.compare(a.title ?? '', b.title ?? ''))
}
