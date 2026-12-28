import { tr, uiLocale } from './uiText.mjs'
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { Copy, Download } from 'lucide-react'
import { Button, IconButton } from './panels'
import { Choice } from './Choice'
import { call } from './player'
import { dayBounds, monthAt } from './insights.mjs'
import { periods, replayCard, replaySummary, replayYears } from './replay.mjs'
import { comparePeriod, monthKey, monthLabel, replayMonths, replayReport, replayText as t } from './replayStats.mjs'
import { ReplayDetails } from './ReplayDetails'
import { drawReplay, posterHeight, posterWidth, replayPNG } from './replayCanvas.mjs'
import './replay.css'

export function Replay({ journal, initial, settings, change }) {
  // Keep the poster stable while a new track starts or a save dialog is open.
  const [snapshot] = useState(() => ({ journal, now: Date.now() }))
  const { now } = snapshot
  const years = useMemo(() => replayYears(snapshot.journal, now), [snapshot])
  const months = useMemo(() => replayMonths(snapshot.journal, now), [snapshot])
  const [period, setPeriod] = useState(initial.selected != null ? 'Дата' : initial.period || 'Год')
  const [year, setYear] = useState(initial.year ?? years[0])
  const [month, setMonth] = useState(months.includes(initial.month) ? initial.month : months[0])
  const locale = uiLocale()
  const { summary, comparison } = useMemo(() => {
    const selection = {
      period, year, month, selected: period === 'Дата' ? initial.selected : null,
      today: dayBounds(now).from,
    }
    return {
      summary: replaySummary(snapshot.journal, selection, now),
      comparison: comparePeriod(selection, now),
    }
  }, [snapshot, period, year, month, initial.selected, locale])
  useEffect(() => {
    if (period === 'Месяц' && month === monthAt(now, -1) && summary.starts &&
        !settings?.privateMode && settings?.replayMonthSeen !== monthKey(month))
      change?.({ replayMonthSeen: monthKey(month) })
  }, [period, month, summary, settings?.privateMode, settings?.replayMonthSeen, change])
  const [measurement, setMeasurement] = useState(null)
  const [status, report] = useState('')
  const [busy, setBusy] = useState(false)
  const saving = useRef(false),
    canvas = useRef(null)
  const [drawError, fail] = useState(false)
  useEffect(() => {
    let active = true
    let timer
    report('')
    const finish = (result) => {
      if (!active) return
      active = false
      clearTimeout(timer)
      setMeasurement({ summary, ...result })
    }
    if (summary.starts) {
      timer = setTimeout(() => finish({ error: true }), 5000)
      call('listenSummary', { ...summary.bounds, previous: comparison.previous, events: true })
        .then((time) => finish({ time }))
        .catch(() => finish({ error: true }))
    }
    return () => {
      active = false
      clearTimeout(timer)
    }
  }, [summary, comparison])
  const details = useMemo(() => measurement?.summary === summary
    ? replayReport(snapshot.journal, summary, comparison, measurement.time, now)
    : null, [measurement, summary, comparison, snapshot])
  const card = useMemo(
    () => measurement?.summary === summary && replayCard(summary, measurement.time),
    [summary, measurement],
  )
  useLayoutEffect(() => {
    if (!card) return
    try {
      drawReplay(canvas.current.getContext('2d'), card)
      fail(false)
    } catch {
      fail(true)
    }
  }, [card])
  async function save(kind = 'png', text) {
    if (saving.current || !card || (drawError && kind !== 'csv')) return
    saving.current = true
    setBusy(true)
    report('')
    try {
      if (kind === 'csv') {
        const saved = await call('saveDocument', { kind: 'stats', text })
        report(saved ? t('Таблица сохранена', 'Spreadsheet saved') : 'Сохранение отменено')
      } else {
        const pixels = await replayPNG(canvas.current)
        if (kind === 'copy') {
          if (!await call('copyReplay', pixels)) throw Error('clipboard')
          report(t('Картинка скопирована', 'Image copied'))
        } else {
          const saved = await call('exportReplay', pixels)
          report(saved ? 'Карточка сохранена' : 'Сохранение отменено')
        }
      }
    } catch {
      report(kind === 'copy'
        ? t('Не удалось скопировать. Повторите попытку или сохраните PNG.', 'Could not copy. Try again or save the PNG.')
        : kind === 'csv' ? t('Не удалось сохранить CSV. Проверьте доступ к папке.', 'Could not save CSV. Check folder access.')
          : 'Не удалось сохранить PNG. Выберите доступную папку и повторите.')
    } finally {
      saving.current = false
      setBusy(false)
    }
  }
  return (
    <div className="replay">
      <div className="replayTools">
        <Choice
          aria-label={tr("Период Replay")}
          value={period}
          disabled={busy}
          onChange={(e) => setPeriod(e.target.value)}
        >
          {initial.selected != null && (
            <option value="Дата">{new Date(initial.selected).toLocaleDateString(locale)}</option>
          )}
          {periods.map((key) => (
            <option key={key} value={key}>
              {tr(key)}
            </option>
          ))}
        </Choice>
        {period === 'Год' && (
          <Choice
            aria-label={tr("Год Replay")}
            value={year}
            disabled={busy}
            onChange={(e) => setYear(+e.target.value)}
          >
            {years.map((value) => (
              <option key={value}>{value}</option>
            ))}
          </Choice>
        )}
        {period === 'Месяц' && (
          <Choice aria-label={t('Месяц Replay', 'Replay month')} value={month} disabled={busy}
            onChange={(e) => setMonth(+e.target.value)}>
            {months.map((at) => <option key={at} value={at}>{monthLabel(at)}</option>)}
          </Choice>
        )}
        {card && !drawError && <>
          <Button primary icon={Download} disabled={busy} aria-busy={busy} onClick={() => save()}>
            {tr("Сохранить PNG")}
          </Button>
          <IconButton title={t('Скопировать картинку', 'Copy image')} icon={Copy} disabled={busy}
            onClick={() => save('copy')} />
        </>}
      </div>
      <div className="replayStatus" role="status">{busy ? tr("Сохранение…") : tr(status)}</div>
      {!summary.starts ? (
        <p>{tr("За этот период в журнале нет запусков. Выберите другой период.")}</p>
      ) : !card ? (
        <p role="status">{tr("Готовим карточку…")}</p>
      ) : (
        <>
          <canvas
            ref={canvas}
            width={posterWidth}
            height={posterHeight}
            hidden={drawError}
            role="img"
            aria-label={[
              card.label,
              card.caption,
              card.headline,
              ...card.metrics.map(([value, name]) => name + ' ' + value),
              card.peak,
              card.footer,
            ].join('. ')}
          />
          {drawError && <p role="alert">{tr("Не удалось нарисовать карточку. Откройте Replay ещё раз.")}</p>}
          <small>{tr("PNG · 1080 × 1350 · Без имён и названий. Сохраняется на вашем устройстве.")}</small>
          {measurement.error && (
            <small>{tr("Время воспроизведения недоступно. На карточке только данные журнала.")}</small>
          )}
          {details && <ReplayDetails key={summary.bounds.from + ':' + summary.bounds.to}
            report={details} period={period} save={save} busy={busy} />}
          <details>
            <summary>{tr("Как посчитано")}</summary>
            <p>{tr("Один запуск учитывается даже при пропуске. Треки различаются по исполнителю и названию. Серия показывает дни с запусками подряд. На графике запуски сгруппированы по местному часу. Время учитывается только по сохранённым интервалам воспроизведения.")}</p>
            {summary.limited && <p>{tr("Журнал заполнен. Ранние запуски могут отсутствовать.")}</p>}
          </details>
        </>
      )}
    </div>
  )
}
