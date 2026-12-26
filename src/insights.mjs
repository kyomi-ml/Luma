export function dayBounds(when) {
  const day = new Date(when)
  day.setHours(0, 0, 0, 0)
  const from = +day
  day.setDate(day.getDate() + 1)
  return { from, to: +day }
}

export function monthAt(when, offset = 0) {
  const d = new Date(when)
  return +new Date(d.getFullYear(), d.getMonth() + offset, 1)
}

export function startsInMonth(journal, when) {
  const begin = monthAt(when),
    end = monthAt(when, 1)
  const days = []
  for (let at = begin; at < end; at = dayBounds(at).to) days.push({ at, count: 0 })
  for (const t of journal) {
    if (!t.failed && t.at >= begin && t.at < end) days[new Date(t.at).getDate() - 1].count++
  }
  return days
}

export function skipsInPeriod(journal, { from, to }) {
  let skipped = 0,
    measured = 0
  for (const t of journal) {
    if (t.failed || !(t.at >= from && t.at < to) || typeof t.skipped !== 'boolean') continue
    measured++
    if (t.skipped) skipped++
  }
  return { measured, skipped }
}

// Match starts by identity. Repeats and starts in the same millisecond can share artist and title.
export function markSkipped(journal, start) {
  if (!start || !journal.length || journal[0] !== start || start.skipped) return journal
  return [{ ...start, skipped: true }, ...journal.slice(1)]
}
