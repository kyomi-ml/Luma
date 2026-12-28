import { useMemo, useState } from 'react'
import { Button, Switch } from './panels'
import { Choice } from './Choice'
import { uiLocale } from './uiText.mjs'
import { replayTime } from './replay.mjs'
import { replayText as t, rankRows } from './replayStats.mjs'
import { prepareReplayCsv } from './replayExport.mjs'

const number = (v, max = 0) => v == null ? '—' : v.toLocaleString(uiLocale(), { maximumFractionDigits: max })
const minutes = (ms) => ms == null ? '—' : ms < 600 ? '< 0.01' : number(ms / 60000, 2)
const date = (v) => new Date(v).toLocaleDateString(uiLocale())
const dayName = (day) => new Date(2023, 0, 1 + day).toLocaleDateString(uiLocale(), { weekday: 'long' })
const hourText = (i) => String(i).padStart(2, '0') + ':00'
function boundsLabel({ from, to }, partial) {
  const first = date(from), last = date(to - 1)
  const time = new Date(to - 1).toLocaleTimeString(uiLocale(), { hour: '2-digit', minute: '2-digit' })
  return (first === last ? first : first + ' — ' + last) + (partial ? ' · ' + time : '')
}

function Difference({ metric, report }) {
  const current = report.current[metric]
  const prior = report.previous?.[metric]
  const format = metric === 'ms' ? minutes : number
  const difference = current == null || prior == null ? null : current - prior
  return <>
    <td>{format(current)}</td>
    <td>{report.previous?.starts || (metric === 'ms' && prior) ? format(prior) : '—'}</td>
    <td>{difference == null || (!report.previous?.starts && metric !== 'ms') ? '—' :
      difference === 0 ? '0' : (difference < 0 ? '−' : '+') + format(Math.abs(difference))}</td>
  </>
}

function HourComparison({ report }) {
  const before = report.previous?.hours
  const hours = report.current.hours
  const maximum = Math.max(1, ...hours, ...(before || []))
  return (
    <details className="replayHours">
      <summary>{t('Сравнить запуски по часам', 'Compare starts by hour')}</summary>
      <ol aria-label={t('Запуски по местному времени', 'Starts by local time')}>
        {hours.map((n, i) => {
          const label = hourText(i) + ' · ' + number(n) + ' / ' + number(before?.[i])
          return <li key={i} title={label} aria-label={label}>
            <i style={{ height: n * 100 / maximum + '%' }} />
            <i style={{ height: (before?.[i] ?? 0) * 100 / maximum + '%' }} />
            {i % 6 === 0 && <span>{hourText(i)}</span>}
          </li>
        })}
      </ol>
      <small>{t('Светлые столбцы — выбранный период, серые — предыдущий.',
        'Light bars show the selected period. Grey bars show the previous one.')}</small>
      <table>
        <thead><tr><th>{t('Час', 'Hour')}</th><th>{t('Сейчас', 'Selected')}</th>
          <th>{t('Ранее', 'Previous')}</th><th>Δ</th></tr></thead>
        <tbody>
          {hours.map((n, i) => (
            <tr key={i}><th scope="row">{hourText(i)}</th><td>{number(n)}</td>
              <td>{number(before[i])}</td><td>{n > before[i] ? '+' : ''}{number(n - before[i])}</td></tr>
          ))}
        </tbody>
      </table>
    </details>
  )
}

export function Comparison({ report, period }) {
  const { current, previous, partial, busyDays, currentStreak, throughToday } = report
  return (
    <details className="replayDetail">
      <summary>{t('Активность и сравнение', 'Activity and comparison')}</summary>
      <dl className="replayActivity">
        <div><dt>{t('Дни с музыкой', 'Active days')}</dt><dd>{number(current.days)}</dd></div>
        <div><dt>{t('Рекорд за период', 'Period streak record')}</dt><dd>{number(current.streak)}</dd></div>
        <div><dt>{t('Текущая серия', 'Current streak')}</dt><dd>{number(currentStreak)}</dd></div>
      </dl>
      {currentStreak > 0 && <small>{throughToday
        ? t('Текущая серия учитывает все сохранённые дни по сегодня.', 'The current streak includes all saved days through today.')
        : t('Текущая серия дошла до вчерашнего дня. Сегодня ещё можно её продолжить.',
          'The current streak runs through yesterday. There is still time to continue today.')}</small>}
      {busyDays.length > 0 && <p>{t('Больше всего запусков', 'Most starts')} · {busyDays.map(dayName).join(', ')}</p>}
      {previous && <>
        <small>{partial && (period === 'Месяц' ? t('Неполный месяц', 'Partial month') : t('Неполный период', 'Partial period'))}
          {partial && ' · '}{boundsLabel(current.bounds, partial)}</small>
        <small>{t('Ранее', 'Previous')} · {boundsLabel(previous.bounds, partial)}</small>
        {!previous.starts && <p>{t('За предыдущий период нет сохранённых запусков.', 'No starts are recorded for the previous period.')}</p>}
        <table className="replayCompare">
          <thead><tr><th>{t('Показатель', 'Measure')}</th><th>{t('Сейчас', 'Selected')}</th>
            <th>{t('Ранее', 'Previous')}</th><th>Δ</th></tr></thead>
          <tbody>
            {[
              ['ms', t('Минуты', 'Minutes')], ['starts', t('Запуски', 'Starts')], ['artists', t('Артисты', 'Artists')],
            ].map(([metric, label]) => <tr key={metric}>
              <th scope="row">{label}</th><Difference metric={metric} report={report} />
            </tr>)}
          </tbody>
        </table>
        {(!current.ms || !previous.ms) && <small>{t('Прочерк означает, что измерений нет.', 'A dash means no measurements are available.')}</small>}
        {previous.starts > 0 && <HourComparison report={report} />}
      </>}
      {!previous && <small>{t('Для всего журнала нет предыдущего периода.', 'All time has no previous period.')}</small>}
    </details>
  )
}

function PageRows({ rows, preview = false }) {
  const [offset, setOffset] = useState(0)
  const limit = 10
  if (!rows.length) return <small>{t('Нет данных для этого порядка.', 'No data for this order.')}</small>
  return (
    <>
      <ol className="replayRanks" start={offset + 1}>
        {rows.slice(offset, offset + limit).map((row, i) => (
          <li key={i}>
            <div>
              <bdi>{preview ? row.type + ' · ' : ''}{[row.artist, row.title].filter(Boolean).join(' — ')}</bdi>
              <small>{number(row.starts)} × · {replayTime(row.ms) || '—'}</small>
            </div>
          </li>
        ))}
      </ol>
      {rows.length > limit && <div className="replayFilter">
        <button className="link" disabled={!offset} onClick={() => setOffset(offset - limit)}>{t('Назад', 'Previous')}</button>
        <small aria-live="polite">{offset + 1}–{Math.min(offset + limit, rows.length)} / {number(rows.length)}</small>
        <button className="link" disabled={offset + limit >= rows.length} onClick={() => setOffset(offset + limit)}>{t('Дальше', 'Next')}</button>
      </div>}
    </>
  )
}

function Rankings({ report }) {
  const [group, setGroup] = useState('artists')
  const [order, setOrder] = useState('starts')
  const rows = useMemo(() => rankRows(report[group], order), [report, group, order])
  return (
    <>
      <div className="replayFilter">
        <Choice aria-label={t('Рейтинг', 'Ranking')} value={group} onChange={(e) => setGroup(e.target.value)}>
          <option value="artists">{t('Артисты', 'Artists')}</option>
          <option value="tracks">{t('Треки', 'Tracks')}</option>
        </Choice>
        <Choice aria-label={t('Сортировка рейтинга', 'Ranking order')} value={order} onChange={(e) => setOrder(e.target.value)}>
          <option value="starts">{t('По запускам', 'By starts')}</option>
          <option value="ms">{t('По минутам', 'By minutes')}</option>
        </Choice>
      </div>
      <PageRows rows={rows} key={group + order} />
      {report.legacyMatches > 0 && <small>{t('Для старых записей учтены только точные совпадения времени запуска.',
        'Older entries use only unambiguous exact launch times.')}</small>}
      {!!report.unassignedMs && <small>{t('Время без привязки к названию', 'Time without a matching title')} · {replayTime(report.unassignedMs)}</small>}
      <small>{t('Названия видны только здесь и не входят в картинку.', 'Names are visible here and excluded from the image.')}</small>
    </>
  )
}

function CsvPreview({ report, save, busy }) {
  const [include, setInclude] = useState(false)
  const preview = useMemo(() => {
    try {
      return prepareReplayCsv(report, include)
    } catch {
      return null
    }
  }, [report, include])
  return (
    <>
      <p>{t('Итоги, запуски по часам и дням недели. Время дано в минутах. Имена и названия включаются по желанию.',
        'Totals, starts by hour and weekday. Time is in minutes. Names and titles are optional.')}</p>
      <Switch label={t('Добавить имена и названия', 'Include names and titles')} value={include}
        onChange={(next) => { if (!busy) setInclude(next) }} />
      {!preview ? <p role="alert">{t('Размер превышает 8 МиБ. Выберите меньший период или уберите названия.',
        'Over 8 MiB. Select a shorter period or omit names.')}</p> : <>
        {preview.redacted && <small>{t('Потенциальные формулы заменены прочерком.', 'Possible formulas are replaced with a dash.')}</small>}
        {include && <>
          <small>{t('Строки с названиями', 'Rows with names')} · {number(preview.names.length)}</small>
          <PageRows rows={preview.names} preview />
        </>}
        <Button disabled={busy} onClick={() => save('csv', preview.text)}>{t('Сохранить CSV', 'Save CSV')}</Button>
      </>}
    </>
  )
}

export function ReplayDetails({ report, period, save, busy }) {
  const [ranks, showRanks] = useState(false)
  const [csv, showCsv] = useState(false)
  return (
    <div className="replayDetails">
      <Comparison report={report} period={period} />
      <details className="replayDetail" onToggle={(e) => showRanks(e.currentTarget.open)}>
        <summary>{t('Личные рейтинги', 'Personal rankings')}</summary>
        {ranks && <Rankings report={report} />}
      </details>
      <details className="replayDetail" onToggle={(e) => showCsv(e.currentTarget.open)}>
        <summary>{t('Экспорт статистики в CSV', 'Export statistics to CSV')}</summary>
        {csv && <CsvPreview {...{ report, save, busy }} />}
      </details>
    </div>
  )
}
