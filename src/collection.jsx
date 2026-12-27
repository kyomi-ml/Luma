import { Choice } from './Choice'
import { tr, uiLocale } from './uiText.mjs'
import { useEffect, useRef, useState, useMemo } from 'react'
import {
  ChevronLeft,
  ChevronRight,
  ListMusic,
  Play,
  Shuffle,
  ChartNoAxesColumn,
  ScanLine,
  Music2,
  Check,
} from 'lucide-react'
import { Button, IconButton, Switch, Tabs } from './panels'
import { engine, call, clock } from './player'
import { duplicates, smart, summary, normalize } from './library.mjs'
import { coverUrl } from './host'
import { dayBounds, monthAt, skipsInPeriod, startsInMonth } from './insights.mjs'
import { periodBounds, periods } from './replay.mjs'

export function useIntegrations(p, settings, notice) {
  const [exclusive, setExclusive] = useState(false),
    [busy, setBusy] = useState(false),
    [status, setStatus] = useState('')
  const pending = useRef(false)
  async function toggle(value) {
    if (pending.current) return
    pending.current = true
    setBusy(true)
    try {
      await engine.exclusive(value, (restored) => {
        setExclusive(false)
        notice(restored
          ? tr('WASAPI отключён. Восстановлен обычный звук.')
          : tr('Не удалось вернуть обычный вывод. Проверьте устройство Windows и перезапустите плеер.'))
      })
      setExclusive(value)
    } catch (e) {
      setExclusive(false)
      notice(e.message)
    } finally {
      pending.current = false
      setBusy(false)
    }
  }
  useEffect(() => {
    let live = true
    const id = settings.discord && !settings.privateMode ? settings.clientId : null
    async function sync() {
      if (settings.discord && !settings.privateMode && !/^\d{17,20}$/.test(id)) {
        setStatus('Проверьте Application ID')
        await call('presence', null)
        return
      }
      try {
        const active = id && p.playing && p.active
        await call(
          'presence',
          id || null,
          active
            ? {
                artist: p.active.artist,
                title: p.active.title,
                end: Math.round((Date.now() + ((p.duration - p.elapsed) * 1000) / p.rate) / 1000),
              }
            : null,
        )
        if (live) setStatus(id ? (active ? 'Статус передан' : 'Ожидание музыки') : '')
      } catch {
        if (live) setStatus('Проверьте Discord и Application ID')
      }
    }
    sync()
    return () => {
      live = false
    }
  }, [settings.privateMode, settings.discord, settings.clientId, p.active?.id, p.playing, p.duration, p.rate])
  return { exclusive, busy, toggle, status }
}

export function PresenceSettings({ settings, change, integration }) {
  return (
    <>
      <h3>Discord Rich Presence</h3>
      <label className="field">
        Application ID
        <input
          className="filter"
          inputMode="numeric"
          placeholder={tr("ID приложения Discord")}
          value={settings.clientId || ''}
          maxLength={20}
          onChange={(e) => change({ clientId: e.target.value.replace(/\D/g, '') })}
        />
      </label>
      <Switch
        label={tr("Показывать трек и исполнителя в Discord")}
        value={settings.discord}
        onChange={(discord) => change({ discord })}
      />
      <small className="muted">
        {tr(integration.status) || tr("Для подключения нужен запущенный Discord и ID вашего приложения Discord.")}
      </small>
    </>
  )
}
export function Versions({ track, entry, patch, selected, choose }) {
  return (
    <div className="menu">
      <p className="muted">
        {track.artist} · {track.title}
      </p>
      {[
        ['', 'По настройкам плеера', true],
        ['catalog', track.file ? 'Исходный файл' : 'Яндекс Музыка', true],
        ['original', 'Восстановленная версия', entry?.audio],
        ['custom', 'Своя версия', patch?.file],
      ].map(([id, title, ok]) => (
        <button key={id} disabled={!ok} onClick={() => choose(id)}>
          <Music2 />
          {tr(title)}
          {(selected || '') === id ? <Check /> : !ok ? <small>{tr("Нет записи")}</small> : null}
        </button>
      ))}
      <small>{tr("Для своей версии укажите аудиофайл через «Подменить».")}</small>
    </div>
  )
}
function ListeningCalendar({ journal, today, selected, pick, locale }) {
  const [month, setMonth] = useState(() => monthAt(today))
  const days = useMemo(() => startsInMonth(journal, month), [journal, month])
  const first = (new Date(month).getDay() + 6) % 7
  const peak = Math.max(1, ...days.map((d) => d.count))
  const shift = (delta) => {
    setMonth(monthAt(month, delta))
    pick(null)
  }
  return (
    <section className="panel listeningCalendar" aria-label={tr("Музыкальный календарь")}>
      <div className="section">
        <h2>{tr("Календарь")}</h2>
        <div className="hrow">
          <IconButton title={tr("Предыдущий месяц")} icon={ChevronLeft} onClick={() => shift(-1)} />
          <strong>{new Date(month).toLocaleDateString(locale, { month: 'long', year: 'numeric' })}</strong>
          <IconButton
            title={tr("Следующий месяц")}
            icon={ChevronRight}
            disabled={month >= monthAt(today)}
            onClick={() => shift(1)}
          />
        </div>
      </div>
      <div className="listeningDays">
        {['Пн', 'Вт', 'Ср', 'Чт', 'Пт', 'Сб', 'Вс'].map((d) => (
          <small key={d}>{tr(d)}</small>
        ))}
        {days.map(({ at, count }, i) => {
          const label = new Date(at).toLocaleDateString(locale) + tr(' · запусков ') + count
          return (
            <button
              key={at}
              disabled={at > today}
              aria-label={label}
              title={label}
              aria-pressed={selected === at}
              aria-current={at === today ? 'date' : undefined}
              style={{
                gridColumnStart: !i ? first + 1 : undefined,
                '--level': count ? 0.05 + (count / peak) * 0.18 : 0,
              }}
              onClick={() => pick(at === selected ? null : at)}
            >
              <span>{i + 1}</span>
              <small>{count || '·'}</small>
            </button>
          )
        })}
      </div>
      <small>{tr("Число запусков по дням. Выберите дату для подробностей.")}</small>
    </section>
  )
}

export function Stats({ p, settings, show }) {
  const locale = uiLocale()
  const [time, report] = useState(null)
  const [period, set] = useState('Год'),
    [year, choose] = useState(new Date().getFullYear()),
    [slide, flip] = useState(0)
  const [selected, pick] = useState(null)
  const [today, setToday] = useState(() => dayBounds(Date.now()).from)
  useEffect(() => {
    const timer = setTimeout(
      () => {
        const current = new Date()
        setToday(dayBounds(current).from)
        choose((old) => (old === new Date(today).getFullYear() ? current.getFullYear() : old))
      },
      Math.max(1, dayBounds(today).to - Date.now() + 50),
    )
    return () => clearTimeout(timer)
  }, [today])
  const bounds = useMemo(
    () => periodBounds({ selected, period, year, today }),
    [period, year, selected, today],
  )
  const result = useMemo(() => summary(p.journal, bounds.from, bounds.to), [p.journal, bounds])
  const { measured, skipped } = useMemo(() => skipsInPeriod(p.journal, bounds), [p.journal, bounds])
  useEffect(() => {
    let live = true
    report(null)
    const refresh = () =>
      call('listenSummary', bounds)
        .then((t) => {
          if (live) report(t)
        })
        .catch(() => {
          if (live) report({ error: true })
        })
    refresh()
    const timer = p.playing ? setInterval(refresh, 10000) : null
    return () => {
      live = false
      clearInterval(timer)
    }
  }, [bounds, p.playing, p.journal])
  const years = useMemo(
    () => [
      ...new Set([new Date(today).getFullYear(), ...p.journal.map((t) => new Date(t.at).getFullYear())]),
    ],
    [today, p.journal],
  )
  const heading =
    selected !== null ? new Date(selected).toLocaleDateString(locale) : period === 'Год' ? year : tr(period)
  const cards = [
    [result.total, 'запусков треков'],
    [result.artists[0]?.[0], 'исполнитель периода'],
    [result.tracks[0]?.[0], 'самый частый трек'],
    [result.days, 'дней с музыкой'],
    [result.distinct, 'разных треков'],
    [(result.hours[0]?.[0] ?? 0) + ':00', 'любимый час'],
  ]
  return (
    <div className="workshop">
      <div className="section" style={{ flexWrap: 'wrap' }}>
        <h1>{tr("Статистика")}</h1>
        {selected === null && period === 'Год' && (
          <Choice aria-label={tr("Год статистики")} value={year} onChange={(e) => choose(+e.target.value)}>
            {years.map((n) => (
              <option key={n}>{n}</option>
            ))}
          </Choice>
        )}
        <Button onClick={() => show({ kind: 'replay', period, year, selected })}>{tr("Открыть Replay")}</Button>
      </div>
      {selected === null ? (
        <Tabs
          values={periods}
          label={tr("Период")}
          value={period}
          onChange={set}
        />
      ) : (
        <div className="section">
          <strong>{heading}</strong>
          <button className="link" onClick={() => pick(null)}>{tr("Вернуться к периодам")}</button>
        </div>
      )}
      {settings.privateMode && <p>{tr("Приватный режим включён. Новые прослушивания не учитываются.")}</p>}
      <div className="listeningSummary listeningTotals">
        <div>
          <strong>{result.total.toLocaleString(locale)}</strong>
          <small>{tr("Запуски за период")}</small>
        </div>
        <div>
          <strong>
            {time?.error
              ? tr("Ошибка")
              : time
                ? !time.ms && result.total
                  ? '—'
                  : time.ms >= 60000
                    ? Math.floor(time.ms / 60000).toLocaleString(locale) + tr(" мин")
                    : Math.floor(time.ms / 1000) + tr(" с")
                : '…'}
          </strong>
          <small>
            {time?.since
              ? tr("Время воспроизведения с ") +
                new Date(Math.max(time.since, bounds.from)).toLocaleDateString(locale)
              : tr("Время воспроизведения")}
          </small>
        </div>
        <div>
          <strong>{measured ? skipped.toLocaleString(locale) : '—'}</strong>
          <small>
            {measured
              ? tr("Пропуски · из ") + measured.toLocaleString(locale) + tr(" запусков")
              : tr("Нет данных о пропусках")}
          </small>
        </div>
      </div>
      <ListeningCalendar journal={p.journal} today={today} selected={selected} pick={pick} locale={locale} />
      {result.total ? (
        <>
          <button className="panel recap" onClick={() => flip((slide + 1) % cards.length)}>
            <small>
              noctlume / {heading} · {slide + 1} / 6
            </small>
            <strong>{cards[slide][0]}</strong>
            <span>{tr(cards[slide][1])} →</span>
          </button>
          <div className="collectionGrid">
            {[
              ['Треки', result.tracks],
              ['Исполнители', result.artists],
            ].map(([label, rows]) => (
              <section className="panel deck" key={label}>
                <h2>{tr(label)}</h2>
                {rows.map(([name, count]) => (
                  <div
                    key={name}
                    className="field rankLine"
                    style={{ '--value': (count / rows[0][1]) * 100 + '%' }}
                  >
                    <span className="truncate" title={name}>
                      {name}
                    </span>
                    {count}
                  </div>
                ))}
              </section>
            ))}
          </div>
          <p>{tr("По локальной истории, до 12 000 запусков. Пропуск учитывается при переходе вперёд более чем за три секунды до конца. Для старых записей время и пропуски могут быть неизвестны.")}</p>
        </>
      ) : (
        <div className="empty">{tr("В этом периоде нет запусков треков")}</div>
      )}
    </div>
  )
}
export function LibraryTools({ library, p, formats, scan, scanRows, stop, save, account }) {
  const [tab, set] = useState('Качество'),
    [filter, search] = useState('')
  const [alt, setAlt] = useState(null),
    job = useRef(0)
  useEffect(
    () => () => {
      job.current++
    },
    [],
  )
  async function find(t) {
    const key = ++job.current
    setAlt({ id: t.id, busy: true })
    try {
      const options = (await call('search', t.title + ' ' + t.artist, 0)).tracks
        .filter(
          (c) =>
            c.id !== t.id &&
            normalize(c.title) === normalize(t.title) &&
            normalize(c.artist) === normalize(t.artist) &&
            Math.abs(c.seconds - t.seconds) < 5,
        )
        .slice(0, 6)
      const tracks = []
      for (const option of options) {
        if (job.current !== key) return
        if ((await call('scanQuality', option.id)).includes('FLAC'))
          tracks.push({ ...option, pinned: true, quality: 'best' })
      }
      if (job.current === key) setAlt({ id: t.id, tracks })
    } catch {
      if (job.current === key) setAlt({ id: t.id, error: true })
    }
  }
  const [limit, expand] = useState(100)
  const rows = useMemo(() => {
    const q = normalize(filter)
    return q ? library.filter((t) => normalize(t.title + ' ' + t.artist).includes(q)) : library
  }, [library, filter])
  const groups = useMemo(() => (tab === 'Дубли' ? duplicates(rows) : []), [rows, tab])
  const lossless = rows.filter((t) => /Lossless|Hi-Res/.test(t.file ? t.format : formats[t.id]))
  return (
    <div className="workshop">
      <h1>{tr("Медиатека")}</h1>
      <div className="section">
        <Tabs label={tr("Анализ")} values={['Качество', 'Дубли']} value={tab} onChange={set} />
        <input
          className="filter"
          placeholder={tr("Фильтр")}
          value={filter}
          onChange={(e) => search(e.target.value)}
        />
      </div>
      <p>{tr("Любимые треки, свои файлы и локальные плейлисты. Проверяется версия из каталога без подмен.")}</p>
      {tab === 'Качество' ? (
        <>
          <div className="hrow presets">
            <Button
              primary
              disabled={!scan && (!account || !rows.some((t) => !t.file))}
              onClick={() => {
                if (scan) stop()
                else void scanRows(rows)
              }}
            >
              {scan ? tr("Остановить") : tr("Проверить качество")}
            </Button>
            <Button
              disabled={!lossless.length}
              onClick={() =>
                save(
                  'Lossless',
                  lossless.map((t) => ({ ...t, pinned: true, quality: 'best' })),
                )
              }
            >{tr("Сохранить FLAC и Hi-Res")}</Button>
          </div>
          <div className="scanMeter">
            <span>{tr("Без потерь · ")}{lossless.length}</span>
            {scan && (
              <>
                <progress value={scan[0]} max={scan[1]} />
                <output>{scan.join(' / ')}</output>
              </>
            )}
          </div>
          {!account && <p>{tr("Для проверки каталога войдите в Яндекс.")}</p>}
          {rows.slice(0, limit).map((t) => (
            <div key={t.id}>
              <div className="hrow">
                <button
                  className="field analysisRow"
                  onClick={() => p.play([{ ...t, pinned: true, quality: 'best' }])}
                >
                  <Play />
                  <span className="grow truncate">
                    {t.title} · {t.artist}
                  </span>
                  <small>{t.file ? t.format || tr("Файл") : formats[t.id] || '—'}</small>
                </button>
                {account && !t.file && formats[t.id] && !formats[t.id].includes('FLAC') && (
                  <button className="link findFlac" disabled={alt?.busy} onClick={() => find(t)}>{tr("Найти FLAC")}</button>
                )}
              </div>
              {alt?.id === t.id &&
                (alt.busy ? (
                  <p>{tr("Проверяю другие издания…")}</p>
                ) : alt.tracks?.length ? (
                  <div className="deck panel">
                    {alt.tracks.map((a) => (
                      <button key={a.id} className="field analysisRow" onClick={() => p.play([a])}>
                        <Play />
                        FLAC · {a.album} · {clock(a.seconds)}
                      </button>
                    ))}
                    <Button onClick={() => save(t.title + ' · FLAC', alt.tracks)}>{tr("Сохранить версии")}</Button>
                  </div>
                ) : (
                  <p>{alt.error ? tr("Сервис недоступен") : tr("Других подходящих изданий в FLAC не найдено")}</p>
                ))}
            </div>
          ))}
          {rows.length > limit && <Button onClick={() => expand((n) => n + 100)}>{tr("Показать ещё")}</Button>}
        </>
      ) : (
        <>
          <h2>{tr("Похожих групп · ")}{groups.length}</h2>
          <p>{tr("Совпадение по названию и исполнителю. Разные издания могут звучать по-разному.")}</p>
          {groups.map((g) => (
            <div className="deck panel" key={g[0].id}>
              <h3>
                {g[0].title} · {g[0].artist}
              </h3>
              {g.map((t) => (
                <button className="field analysisRow" key={t.id} onClick={() => p.play([t])}>
                  <Play />
                  {t.album || t.format || tr("Без альбома")} · {clock(t.seconds)}
                </button>
              ))}
            </div>
          ))}
        </>
      )}
    </div>
  )
}
const emptyRule = { term: '', mode: '', duration: 0 }
export function SmartList({ library, formats, rules, setRules, p, renderRows, save, go }) {
  const [rule, set] = useState(emptyRule),
    [name, rename] = useState('')
  const rows = useMemo(() => smart(library, rule, formats), [library, rule, formats])
  return (
    <div className="workshop">
      <h1>{tr("Умные плейлисты")}</h1>
      <div className="section presets hrow">
        {rules.map((r) => (
          <button
            key={r.name}
            onClick={() => {
              rename(r.name)
              set(r.rule)
            }}
          >
            {r.name}
          </button>
        ))}
      </div>
      <div className="deck panel">
        <div className="fields">
          <input
            className="filter"
            placeholder={tr("Исполнитель, альбом, трек")}
            value={rule.term}
            onChange={(e) => set({ ...rule, term: e.target.value })}
          />
          <Choice
            aria-label={tr("Условие")}
            value={rule.mode}
            onChange={(e) => set({ ...rule, mode: e.target.value })}
          >
            <option value="">{tr("Вся коллекция")}</option>
            <option value="local">{tr("Мои файлы")}</option>
            <option value="explicit">Explicit</option>
            <option value="clean">{tr("Без пометки E")}</option>
            <option value="lossless">{tr("Без потерь")}</option>
          </Choice>
          <Choice
            aria-label={tr("Длительность")}
            value={rule.duration}
            onChange={(e) => set({ ...rule, duration: +e.target.value })}
          >
            {[0, 2, 3, 4, 5, 8, 15].map((n) => (
              <option key={n} value={n}>
                {n ? tr('До ') + n + tr(' мин') : tr('Любая длина')}
              </option>
            ))}
          </Choice>
        </div>
        {rule.mode === 'lossless' && (
          <button className="link" onClick={() => go('tools')}>{tr("Проверить форматы Яндекса →")}</button>
        )}
        <p>{tr("Состав пересчитывается по любимым трекам, файлам и локальным плейлистам.")}</p>
        <div className="hrow presets">
          <input
            className="filter"
            placeholder={tr("Название правила")}
            value={name}
            onChange={(e) => rename(e.target.value)}
          />
          <Button
            disabled={!name.trim()}
            onClick={() =>
              setRules((prev) => [{ name: name.trim(), rule }, ...prev.filter((r) => r.name !== name.trim())])
            }
          >{tr("Сохранить правило")}</Button>
          {rules.some((r) => r.name === name) && (
            <Button
              onClick={() => {
                setRules((prev) => prev.filter((r) => r.name !== name))
                rename('')
              }}
            >{tr("Удалить правило")}</Button>
          )}
        </div>
      </div>
      <div className="section">
        <Button primary disabled={!rows.length} onClick={() => p.play(rows)}>{tr("Слушать · ")}{rows.length}
        </Button>
        <Button disabled={!rows.length} onClick={() => save(name || tr('Подборка'), rows)}>{tr("Сохранить копию")}</Button>
      </div>
      {renderRows(rows)}
    </div>
  )
}
