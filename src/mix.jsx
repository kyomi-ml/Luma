import { useState, useMemo, useEffect } from 'react'
import { Play, Library, RefreshCw, Moon } from 'lucide-react'
import { deadlineAt, filterMix, genres, secondsLeft, timedMix } from './mix.mjs'
import { playRate, tempo } from './soundPlan.mjs'
import { Button, IconButton, Tabs, Switch } from './panels'
import { clock } from './player'
import './soundNext.css'

const readable = (at, seconds = false) =>
  new Date(at).toLocaleTimeString('ru-RU', {
    hour: '2-digit',
    minute: '2-digit',
    second: seconds ? '2-digit' : undefined,
  })
function finishText(now, seconds, end) {
  const finish = now + Math.round(seconds * 1000)
  const tomorrow = new Date(now).toDateString() !== new Date(finish).toDateString()
  const delta = Math.round((finish - end) / 1000)
  return (
    (tomorrow ? 'Завтра в ' : 'В ') +
    readable(finish, true) +
    ' · ' +
    (delta ? 'на ' + clock(Math.abs(delta)) + (delta < 0 ? ' раньше' : ' позже') : 'точно к цели')
  )
}
function useTime(active) {
  const [stamp, set] = useState(Date.now)
  useEffect(() => {
    if (!active) return
    set(Date.now())
    const id = setInterval(() => set(Date.now()), 1000)
    return () => clearInterval(id)
  }, [active])
  return active ? stamp : Date.now()
}

export function MixProgress({ p, settings }) {
  const now = useTime(!p.playing)
  const remaining = secondsLeft(p.queue.slice(p.index), settings, p.analyses.current, p.elapsed, p.duration)
  return (
    <section className="mixProgress">
      <strong>Цель · {readable(p.goal.end)}</strong>
      <span>
        Осталось {clock(Math.round(remaining))} · {playRate(settings)}×
      </span>
      <span>{finishText(now, remaining, p.goal.end)}</span>
      <small>
        {p.goal.edited
          ? 'Сохраняем ваш порядок'
          : !p.playing
            ? 'Пересчитаем очередь при продолжении'
            : 'План уточняется при смене скорости'}
      </small>
    </section>
  )
}

export function Mix({ sources, history, play, save, settings = {}, analyses }) {
  const [minutes, setMinutes] = useState('30')
  const [seed, setSeed] = useState(Math.random)
  const [source, setSource] = useState(0)
  const [fresh, setFresh] = useState(false)
  const [byClock, setByClock] = useState(false)
  const [when, setWhen] = useState(() => readable(Date.now() + 1800000))
  const [end, setEnd] = useState(null)
  const [filters, setFilters] = useState({})
  const now = useTime(byClock)
  const target = byClock ? end : now + Number(minutes) * 60000
  const limit = byClock ? Math.max(0, Math.ceil((target - now) / 1000)) : Number(minutes) * 60
  const tracks = sources[source].rows
  const styles = useMemo(
    () => [...new Set(tracks.flatMap(genres))].sort((a, b) => a.localeCompare(b, 'ru')),
    [tracks],
  )
  const filter = (key) => ({
    value: filters[key] || '',
    onChange: (e) => setFilters({ ...filters, [key]: e.target.value }),
  })
  const filtered = useMemo(
    () =>
      filterMix(
        tracks,
        {
          ...filters,
          recent: fresh ? new Set(history.slice(0, 30).map((t) => t.id)) : null,
        },
        analyses,
      ),
    [tracks, filters, analyses, fresh, history],
  )
  const { rate, slowed, gapless, fade, autoDJ, adaptiveTransition, trimLong, skipSilence } = settings
  // Keep the preview stable while transport ticks arrive. Refill at most once per 15-second window.
  const windowKey = Math.floor(limit / 15)
  const mix = useMemo(() => {
    let n = Math.floor(seed * 4294967296)
    const random = () => (n = (Math.imul(1664525, n) + 1013904223) >>> 0) / 4294967296
    return timedMix(filtered.rows, limit / 60, random, { settings, analyses, nearest: byClock })
  }, [
    filtered,
    seed,
    byClock,
    windowKey,
    target && byClock ? target : minutes,
    analyses,
    rate,
    slowed,
    gapless,
    fade,
    autoDJ,
    adaptiveTransition,
    trimLong,
    skipSilence,
  ])
  const invalid = Number(filters.minBpm) > Number(filters.maxBpm) && !!filters.maxBpm
  const short = mix.seconds + 30 < limit
  return (
    <div className="mixBody">
      <label className="field">
        Источник
        <select
          value={source}
          onChange={(e) => {
            setSource(+e.target.value)
            setFilters({ ...filters, genre: '' })
          }}
        >
          {sources.map((s, i) => (
            <option value={i} key={i}>
              {s.title}
            </option>
          ))}
        </select>
      </label>
      <div className="field">
        Цель
        <Tabs
          label="Цель микса"
          values={['Длительность', 'Ко времени']}
          value={byClock ? 'Ко времени' : 'Длительность'}
          onChange={(v) => {
            setByClock(v === 'Ко времени')
            setEnd(deadlineAt(when))
          }}
        />
      </div>
      {byClock ? (
        <label className="field">
          {end && new Date(end).toDateString() !== new Date(now).toDateString()
            ? 'Закончить завтра'
            : 'Закончить к'}
          <input
            className="filter"
            type="time"
            value={when}
            onChange={(e) => {
              setWhen(e.target.value)
              setEnd(deadlineAt(e.target.value))
            }}
          />
        </label>
      ) : (
        <div className="field">
          Минуты
          <Tabs
            label="Длина микса"
            values={['15', '30', '45', '60', '90']}
            value={minutes}
            onChange={setMinutes}
          />
        </div>
      )}
      <div className="mixFilters">
        <label>
          Настроение
          <select aria-label="Настроение" {...filter('mood')}>
            <option value="">Любое</option>
            {['Спокойное', 'Ровное', 'Бодрое'].map((v) => (
              <option key={v}>{v}</option>
            ))}
          </select>
        </label>
        <label>
          Жанр
          <select aria-label="Жанр" {...filter('genre')} disabled={!styles.length}>
            <option value="">{styles.length ? 'Любой' : 'Нет жанров'}</option>
            {styles.map((v) => (
              <option key={v}>{v}</option>
            ))}
          </select>
        </label>
        <div>
          Темп · BPM
          <div className="mixTempo">
            <input
              className="filter"
              aria-label="Минимальный BPM"
              type="number"
              min="30"
              max="300"
              placeholder="от"
              {...filter('minBpm')}
            />
            <input
              className="filter"
              aria-label="Максимальный BPM"
              type="number"
              min="30"
              max="300"
              placeholder="до"
              {...filter('maxBpm')}
            />
          </div>
        </div>
        <label>
          Один трек
          <select {...filter('maxMinutes')}>
            <option value="">Любой длины</option>
            {[2, 3, 4, 5, 7, 10].map((v) => (
              <option value={v} key={v}>
                До {v} мин
              </option>
            ))}
          </select>
        </label>
      </div>
      {(filters.mood || filters.minBpm || filters.maxBpm) && (
        <p className="muted">
          Настроение оценивается по тегам, названию и темпу. При выборе BPM нужны теги или анализ записи.
        </p>
      )}
      <Switch label="Пропустить последние 30 прослушанных" value={fresh} onChange={setFresh} />
      {invalid ? (
        <p role="status">Минимальный темп выше максимального.</p>
      ) : !limit ? (
        <p role="status">Выберите время окончания.</p>
      ) : mix.rows.length ? (
        <>
          <div className="mixPreview">
            <div className="covers">
              {mix.rows
                .filter((t) => t.cover)
                .slice(0, 4)
                .map((t) => (
                  <img key={t.id} src={t.cover} alt="" />
                ))}
            </div>
            <div className="grow">
              <h2>{clock(Math.round(mix.seconds))}</h2>
              <small>
                Треков · {mix.rows.length} · {playRate(settings)}×
              </small>
            </div>
            <IconButton title="Другой вариант" icon={RefreshCw} onClick={() => setSeed(Math.random())} />
          </div>
          <p>
            {finishText(now, mix.seconds, target)}
            {short && (
              <>
                <br />
                Чтобы продлить микс, {filtered.hint}.
              </>
            )}
          </p>
          <ol className="mixRows">
            {mix.rows.map((t) => {
              const bpm = tempo(t, analyses)
              return (
                <li key={t.id}>
                  <span className="truncate">
                    {t.title} · {t.artist}
                  </span>
                  {bpm > 0 && <small>{bpm} BPM</small>}
                  <small>{clock(t.seconds)}</small>
                </li>
              )
            })}
          </ol>
          <p className="muted">
            Прогноз учитывает скорость, переходы и известные границы тишины. В конце подборки плеер
            остановится.
          </p>
          <div className="hrow">
            <Button
              primary
              icon={Play}
              onClick={() => play(mix.rows, byClock ? { end, pool: filtered.rows } : null)}
            >
              Слушать
            </Button>
            <Button icon={Library} onClick={() => save('Микс · ' + clock(Math.round(mix.seconds)), mix.rows)}>
              Сохранить
            </Button>
          </div>
        </>
      ) : (
        <p className="muted" role="status">
          Нет подходящих треков. Увеличьте время, {filtered.hint}.
        </p>
      )}
    </div>
  )
}

export function Sleep({ player, close }) {
  const [now, setNow] = useState(Date.now)
  const stop = player.sleep
  useEffect(() => {
    if (!(stop > 0)) return
    const id = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(id)
  }, [stop])
  function choose(value) {
    player.setSleep(value)
    close()
  }
  return (
    <div className="menu">
      <p className="muted">
        {stop === 'track'
          ? 'До конца трека'
          : stop
            ? 'До паузы · ' + clock(Math.max(0, Math.ceil((stop - now) / 1000)))
            : 'Когда поставить музыку на паузу?'}
      </p>
      {[10, 20, 30, 45, 60].map((minutes) => (
        <button key={minutes} onClick={() => choose(Date.now() + minutes * 60000)}>
          <Moon />
          {minutes} мин
        </button>
      ))}
      {player.active && (
        <button onClick={() => choose('track')}>
          <Moon />В конце трека
        </button>
      )}
      {stop && <Button onClick={() => choose(null)}>Отключить таймер</Button>}
    </div>
  )
}
