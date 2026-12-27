import { dayBounds } from './insights.mjs'
import { fingerprint } from './library.mjs'
import { tr, uiLocale } from './uiText.mjs'

export const periods = ['Сегодня', 'Неделя', 'Месяц', 'Год', 'Всё']

// Keep the calendar and Replay on the same local, half-open date ranges.
export function periodBounds({ selected = null, period, year, today }) {
  if (selected !== null) return dayBounds(selected)
  const start = new Date(today)
  if (period === 'Неделя') start.setDate(start.getDate() - 6)
  if (period === 'Месяц') start.setDate(1)
  if (period === 'Год') start.setFullYear(year, 0, 1)
  return {
    from: period === 'Всё' ? 0 : +start,
    to: period === 'Год' ? +new Date(year + 1, 0, 1) : Number.MAX_SAFE_INTEGER,
  }
}

const shortDate = (at) => new Date(at).toLocaleDateString(uiLocale())
const valid = (t, now) => Number.isSafeInteger(t?.at) && t.at >= 0 && t.at <= now && !t.failed

export function replayYears(journal, now) {
  const years = new Set([new Date(now).getFullYear()])
  for (const t of journal) if (valid(t, now)) years.add(new Date(t.at).getFullYear())
  return [...years].sort((a, b) => b - a)
}

function periodLabel({ selected = null, period, year, today }, bounds) {
  if (selected !== null || period === 'Сегодня') return shortDate(bounds.from)
  if (period === 'Всё') return tr('Всё время')
  if (period === 'Год') return String(year)
  if (period === 'Неделя') return shortDate(bounds.from) + ' — ' + shortDate(today)
  return new Date(today).toLocaleDateString(uiLocale(), { month: 'long', year: 'numeric' })
}

// Deliberately return only numbers and a calendar label. Never hand track or profile data to the painter.
export function replaySummary(journal, selection, now) {
  const bounds = periodBounds(selection)
  bounds.to = Math.min(now + 1, bounds.to)
  const unique = new Set(),
    days = new Set(),
    hours = Array(24).fill(0)
  let starts = 0
  for (const t of journal) {
    if (!valid(t, now) || t.at < bounds.from || t.at >= bounds.to) continue
    starts++
    unique.add(fingerprint(t))
    days.add(dayBounds(t.at).from)
    hours[new Date(t.at).getHours()]++
  }
  let streak = 0,
    run = 0,
    next = null
  for (const day of [...days].sort((a, b) => a - b)) {
    run = day === next ? run + 1 : 1
    streak = Math.max(run, streak)
    next = dayBounds(day).to
  }
  return {
    bounds,
    label: periodLabel(selection, bounds),
    starts,
    distinct: unique.size,
    days: days.size,
    streak,
    hours,
    limited: journal.length >= 12000,
  }
}

const number = (value) => value.toLocaleString(uiLocale())
export function replayCard(summary, measured) {
  if (!summary.starts) return null
  const ms = measured?.ms
  const time =
    Number.isSafeInteger(ms) && ms > 0
      ? ms >= 60000
        ? number(Math.floor(ms / 60000)) + tr(' мин')
        : ms >= 1000
          ? number(Math.floor(ms / 1000)) + tr(' с')
          : tr('< 1 с')
      : null
  const { starts, distinct, days, streak, hours, limited } = summary
  const peak = Math.max(...hours)
  const hour = String(hours.indexOf(peak)).padStart(2, '0')
  const singlePeak = hours.lastIndexOf(peak) === hours.indexOf(peak)
  return {
    label: summary.label,
    headline: time || number(starts),
    caption: tr(time ? 'Время воспроизведения' : 'Запуски треков'),
    metrics: [
      time ? [number(starts), tr('Запуски треков')] : [number(days), tr('Дни с музыкой')],
      [number(distinct), tr('Разные треки')],
      days > 1 ? [number(streak), tr('Дни подряд · рекорд')] : [number(peak), tr('Максимум за час')],
    ],
    hours,
    peak: singlePeak
      ? tr('Пик в ') + hour + ':00'
      : tr('Часов на пике · ') + number(hours.filter((n) => n === peak).length),
    footer: limited
      ? tr('В журнале сохранены последние 12 000 запусков')
      : tr('По сохранённой статистике на устройстве'),
  }
}
