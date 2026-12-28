import { useEffect, useMemo, useReducer, useRef, useState } from 'react'
import { AudioLines, ChevronDown, Play, RefreshCw, X } from 'lucide-react'
import { tr, uiLocale } from './uiText.mjs'
import { Button, IconButton } from './panels'
import { call, clock } from './player'
import { restoreSense, sensePresets } from './sense.mjs'
import { replayTime, replayWeek } from './replay.mjs'
import { monthKey, monthLabel, recentMonth, replayText as t } from './replayStats.mjs'
import './homeListening.css'

export function SenseStrip({ settings, show, change, p, localIndex, source, Cover }) {
  const panel = useRef()
  const saved = useMemo(() => sensePresets(settings), [settings.sensePresets, settings.privateMode])
  const analyses = p.analyses.current
  const mix = useMemo(
    () => restoreSense(settings, localIndex, analyses),
    [
      settings.senseLast,
      settings.privateMode,
      settings.rate,
      settings.slowed,
      settings.fade,
      settings.gapless,
      settings.trimLong,
      settings.skipSilence,
      settings.adaptiveTransition,
      settings.autoDJ,
      localIndex,
      analyses,
    ],
  )
  const total = mix?.rows.length || 0
  return (
    <section className="senseStrip panel homeListening" aria-label="Sense" ref={panel}>
      <div className="grow">
        <h2>Sense</h2>
        <small>{tr('Подборки из ваших файлов')}</small>
      </div>
      <Button icon={AudioLines} onClick={() => show({ kind: 'sense' })}>
        {tr('Открыть Sense')}
      </Button>
      {mix && (
        <details className="lastMix">
          <summary>
            {total > 0 && (
              <span className="mixCovers" aria-hidden="true">
                {mix.rows.slice(0, 3).map((track, i) => (
                  <Cover key={i} item={track} />
                ))}
              </span>
            )}
            <span className="grow">
              <strong>{tr('Последний микс')}</strong>
              <small>
                {total > 0 && tr('Треков · ') + total + ' · ' + clock(Math.round(mix.seconds))}
                {!!mix.missing && (total ? ' / ' : '') + tr('Недоступно · ') + mix.missing}
              </small>
            </span>
            <ChevronDown aria-hidden="true" />
          </summary>
          {total ? (
            <ol>
              {mix.rows.map((track, i) => (
                <li key={i}>
                  <span className="truncate">
                    {track.title} · {track.artist}
                  </span>
                  <small>{clock(Math.round(track.seconds))}</small>
                </li>
              ))}
            </ol>
          ) : (
            <small>{tr('Добавьте записи в медиатеку или соберите новый микс.')}</small>
          )}
          <div className="lastMixActions">
            {total > 0 && (
              <Button icon={Play} onClick={() => p.playMix(mix.rows.map(source))}>
                {tr('Слушать снова')}
              </Button>
            )}
            <IconButton
              title={tr('Убрать последний микс')}
              icon={X}
              onClick={() => {
                change({ senseLast: null })
                panel.current.querySelector('button')?.focus()
              }}
            />
          </div>
        </details>
      )}
      {!!saved.length && (
        <div className="senseButtons">
          {saved.slice(0, 4).map((preset) => (
            <button key={preset.name} onClick={() => show({ kind: 'sense', preset })}>
              <Play size={14} />
              {preset.name}
            </button>
          ))}
        </div>
      )}
    </section>
  )
}

function useWeek(journal, playing) {
  const [revision, refresh] = useReducer((n) => n + 1, 0)
  const week = useMemo(() => replayWeek(journal, Date.now()), [journal, playing, revision])
  const [time, setTime] = useState(null)
  useEffect(() => {
    let live = true
    let timeout, timer
    function wake() {
      if (!document.hidden) refresh()
    }
    function finish(ms) {
      if (!live) return
      live = false
      clearTimeout(timeout)
      const valid = Number.isSafeInteger(ms) && ms >= 0
      setTime({ week, journal, ms: valid ? ms : null, error: !valid })
    }
    document.addEventListener('visibilitychange', wake)
    if (!document.hidden) {
      const midnight = week.days.at(-1).to - Date.now() + 50
      timer = setTimeout(wake, Math.max(50, playing ? Math.min(60000, midnight) : midnight))
      timeout = setTimeout(() => finish(null), 5000)
      call('listenSummary', week.bounds)
        .then((value) => finish(value?.ms))
        .catch(() => finish(null))
    }
    return () => {
      live = false
      clearTimeout(timer)
      clearTimeout(timeout)
      document.removeEventListener('visibilitychange', wake)
    }
  }, [week, playing, journal])
  const sameWindow = time?.journal === journal && time.week.bounds.from === week.bounds.from
  return { week, refresh, time: sameWindow ? time : null, pending: time?.week !== week }
}

function MonthLink({ journal, now, show, settings, change }) {
  const element = useRef(null)
  const [presented, setPresented] = useState('')
  const { replayMonthSeen, replayMonthShown, privateMode } = settings
  const month = useMemo(() => recentMonth(journal, now, {
    privateMode, replayMonthSeen,
    replayMonthShown: replayMonthShown === presented ? null : replayMonthShown,
  }), [journal, now, privateMode, replayMonthSeen, replayMonthShown, presented])
  const key = month == null ? '' : monthKey(month)
  // A widget below the fold or in a hidden window has not been shown yet.
  useEffect(() => {
    if (!element.current || !key || presented === key) return
    let visible = false
    let saved = false
    function mark() {
      if (saved || document.hidden || !visible) return
      saved = true
      setPresented(key)
      change({ replayMonthShown: key })
    }
    const observer = new IntersectionObserver(([entry]) => {
      visible = entry.isIntersecting && entry.intersectionRatio >= 0.5
      mark()
    }, { threshold: 0.5 })
    observer.observe(element.current)
    document.addEventListener('visibilitychange', mark)
    return () => {
      saved = true
      observer.disconnect()
      document.removeEventListener('visibilitychange', mark)
    }
  }, [key, presented, change])
  if (!key) return null
  return (
    <div className="replayMonthLink" ref={element}>
      <button type="button" className="link" onClick={() => show({ kind: 'replay', period: 'Месяц', month })}>
        {t('Итоги месяца', 'Monthly recap')} · {monthLabel(month)}
      </button>
      <IconButton title={t('Скрыть итоги месяца', 'Dismiss monthly recap')} icon={X}
        onClick={() => change({ replayMonthSeen: key })} />
    </div>
  )
}

export function ReplayStrip({ journal, playing, show, settings, change }) {
  const { week, time, refresh, pending } = useWeek(journal, playing)
  const locale = uiLocale()
  const labels = useMemo(() => {
    const short = new Intl.DateTimeFormat(locale, { weekday: 'short' })
    const full = new Intl.DateTimeFormat(locale, { dateStyle: 'full' })
    return week.days.map((day) => ({
      ...day,
      title: full.format(day.from) + ' · ' + tr('Запусков · ') + day.starts,
      name: short.format(day.from),
    }))
  }, [locale, week])
  const high = Math.max(1, ...week.days.map((day) => day.starts))
  const duration = replayTime(time?.ms)
  return (
    <section className="panel replayEntry homeListening" aria-label="Replay">
      <div className="grow">
        <h2>Replay</h2>
        <small>{tr('Последние 7 дней')}</small>
      </div>
      <IconButton title={tr('Обновить Replay')} icon={RefreshCw} disabled={pending} onClick={refresh} />
      <Button onClick={() => show({ kind: 'replay' })}>{tr('Открыть Replay')}</Button>
      {settings && change && !settings.privateMode &&
        <MonthLink {...{ journal, show, settings, change }} now={week.bounds.to - 1} />}
      <div className="weekReport">
        <div className="weekNumbers" aria-busy={pending}>
          <button
            type="button"
            className="weekSummary"
            onClick={() => show({ kind: 'replay', period: 'Неделя' })}
          >
            <small>{tr(duration ? 'Время воспроизведения' : 'Запуски треков')}</small>
            <strong>{duration || week.starts.toLocaleString(locale)}</strong>
            {duration && <small>{tr('Запусков · ') + week.starts.toLocaleString(locale)}</small>}
          </button>
          <div role="status">{time?.error && <small>{tr('Время недоступно')}</small>}</div>
          {week.artist && (
            <div className="weekArtist">
              <small>{tr('Слушали чаще всего')}</small>
              <strong className="truncate" title={week.artist}>
                {week.artist}
              </strong>
            </div>
          )}
        </div>
        <ol className="weekDays" aria-label={tr('Запуски треков')}>
          {labels.map((day) => (
            <li key={day.from}>
              <button
                type="button"
                title={day.title}
                aria-label={day.title}
                onClick={() => show({ kind: 'replay', selected: day.from })}
              >
                <span>{day.starts || '–'}</span>
                <i aria-hidden="true" style={{ '--ratio': day.starts / high }} />
                <span>{day.name}</span>
              </button>
            </li>
          ))}
        </ol>
      </div>
    </section>
  )
}
