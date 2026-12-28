import { replayText as t, monthKey } from './replayStats.mjs'
import { uiLocale } from './uiText.mjs'

const limit = 8 * 1024 * 1024
const two = (n) => String(n).padStart(2, '0')
const localDay = (at) => monthKey(at) + '-' + two(new Date(at).getDate())
const localTime = (at) => {
  const d = new Date(at)
  return [d.getHours(), d.getMinutes(), d.getSeconds()].map(two).join(':')
}
const minutes = (ms) => ms > 0 ? +(ms / 60000).toFixed(4) : ''
const quote = (v) => '"' + String(v ?? '').replaceAll('"', '""') + '"'

export function csvName(input) {
  if (typeof input !== 'string') return ''
  if (input.length > limit) throw Error('size')
  const s = input.replace(/[\s\p{Cc}\p{Cf}]+/gu, ' ').trim()
  return /^[=+\-@]/.test(s.normalize('NFKC').trimStart()) ? '—' : s
}

// No paths, timestamps of individual listens, account or track IDs.
// Preview uses the exact sanitized strings passed to the CSV writer.
export function prepareReplayCsv(report, includeNames) {
  const lines = ['\uFEFF']
  const encoder = new TextEncoder()
  let bytes = 3
  const names = []
  let redacted = false
  function write(fields) {
    const line = fields.map(quote).join(',') + '\r\n'
    bytes += encoder.encode(line).length
    if (bytes > limit) throw Error('size')
    lines.push(line)
  }
  write([
    t('Период', 'Period'), t('Начало', 'From'), t('Конец', 'Through'), t('До', 'Through time'),
    t('Категория', 'Category'), t('Час или день', 'Hour or day'),
    t('Исполнитель', 'Artist'), t('Трек', 'Track'), t('Запуски', 'Starts'),
    t('Минуты', 'Minutes'), t('Исполнителей', 'Artists'), t('Треков', 'Tracks'),
    t('Дней', 'Days'), t('Серия за период', 'Period streak'),
  ])
  for (const [part, label] of [[report.current, t('Выбранный', 'Selected')], [report.previous, t('Предыдущий', 'Previous')]]) {
    if (!part) continue
    const through = part.bounds.to - 1
    const base = [
      label, part.bounds.from ? localDay(part.bounds.from) : '', localDay(through), localTime(through),
    ]
    write([...base, t('Итого', 'Total'), '', '', '', part.starts, minutes(part.ms),
      part.artists, part.distinct, part.days, part.streak])
    part.hours.forEach((v, hour) =>
      write([...base, t('Час', 'Hour'), two(hour) + ':00', '', '', v, '', '', '', '', '']))
    if (part !== report.current) continue
    report.weekdays.forEach((v, day) => {
      const weekday = new Date(2023, 0, 1 + day).toLocaleDateString(uiLocale(), { weekday: 'long' })
      write([...base, t('День недели', 'Weekday'), weekday, '', '', v, '', '', '', '', ''])
    })
    if (!includeNames) continue
    for (const group of [report.artists, report.tracks]) {
      const type = group === report.artists ? t('Исполнитель', 'Artist') : t('Трек', 'Track')
      for (const row of group) {
        const artist = csvName(row.artist), title = csvName(row.title)
        if ((artist === '—' && row.artist !== '—') || (title === '—' && row.title !== '—')) redacted = true
        names.push({ type, artist, title, starts: row.starts, ms: row.ms })
        write([...base, type, '', artist, title, row.starts, minutes(row.ms), '', '', '', ''])
      }
    }
  }
  return { text: lines.join(''), names, redacted }
}
