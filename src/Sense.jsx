import { useEffect, useRef, useState } from 'react'
import { AudioLines, BookmarkPlus, Play, RotateCcw, Trash2 } from 'lucide-react'
import { Button, IconButton, Switch } from './panels'
import { clock } from './player'
import { initialSense, planSense, saveScenario, scenes, sensePresets } from './sense.mjs'
import './sense.css'

export function SenseStrip({ settings, show }) {
  const saved = sensePresets(settings)
  return (
    <section className="senseStrip panel">
      <div className="grow">
        <h2>Sense</h2>
        <small>Подборки из ваших файлов</small>
      </div>
      <Button icon={AudioLines} onClick={() => show({ kind: 'sense' })}>Открыть Sense</Button>
      {!!saved.length && (
        <div className="senseButtons">
          {saved.slice(0, 4).map((preset) => (
            <button key={preset.name} onClick={() => show({ kind: 'sense', preset })}>
              <Play size={14} />{preset.name}
            </button>
          ))}
        </div>
      )}
    </section>
  )
}

function Dynamics({ plan }) {
  const known = plan.points.filter((point) => point.bpm)
  if (!known.length) return <p className="muted">Темп неизвестен. Добавьте BPM в теги или запустите анализ аудио.</p>
  const max = Math.max(...known.map((point) => point.bpm))
  const min = Math.min(...known.map((point) => point.bpm))
  const x = (point) => 6 + 488 * point.at / plan.seconds
  const y = (point) => min === max ? 40 : 72 - 64 * (point.bpm - min) / (max - min)
  const label = 'Темп исходных записей · ' + (max === min ? min : min + '–' + max) +
    ' BPM · известно ' + known.length + ' из ' + plan.points.length
  return (
    <figure className="senseChart">
      <figcaption>{label}</figcaption>
      <svg viewBox="0 0 500 84" role="img" aria-label={label}>
        {[8, 40, 72].map((line) => <path key={line} d={'M6 ' + line + 'h488'} stroke="currentColor" opacity=".14" />)}
        {plan.points.map((point, i, all) => {
          const prev = all[i - 1]
          if (!point.bpm) return null
          return (
            <g key={i}>
              <title>{plan.rows[i].title} · {point.bpm} BPM</title>
              {prev?.bpm && (
                <line x1={x(prev)} x2={x(point)} y1={y(prev)} y2={y(point)} stroke="currentColor" strokeWidth="2" />
              )}
              <circle cx={x(point)} cy={y(point)} r="3.2" fill="currentColor" />
            </g>
          )
        })}
      </svg>
      <small>0:00 <span>{clock(Math.round(plan.seconds))}</span></small>
      {known.length < plan.points.length && <small>Пропуски означают, что данных о темпе нет.</small>}
    </figure>
  )
}

function summary(spec) {
  return [
    scenes[spec.scene].title,
    spec.end
      ? 'К ' + new Date(spec.end).toLocaleTimeString('ru', { hour: '2-digit', minute: '2-digit' })
      : spec.minutes + ' мин',
    spec.liked && 'Только любимые',
    spec.days > 0 && 'Без повторов · ' + spec.days + ' дн.',
    (spec.min || spec.max) && (spec.min || 30) + '–' + (spec.max || 300) + ' BPM',
    ...spec.include,
    ...spec.exclude.map((term) => 'Исключить · ' + term),
    ...spec.terms.map((term) => 'В тегах · ' + term),
  ].filter(Boolean).join(' / ')
}

export function Sense({ p, files, likedIds, settings, change, profile, analyses, preset, close, go, save }) {
  const saved = sensePresets(settings)
  const [input, setInput] = useState(preset || initialSense)
  const [busy, setBusy] = useState(false)
  const [result, setResult] = useState(null)
  const [error, fail] = useState('')
  const [message, report] = useState('')
  const [name, rename] = useState('')
  const [removed, undo] = useState(null)
  const job = useRef(null)
  const plan = result?.files === files ? result.plan : null
  function edit(patch) {
    setInput({ ...input, ...patch })
    setResult(null)
    fail('')
    report('')
  }
  function start(mix) {
    const end = mix.spec.end
    if (end && Date.now() >= end) return fail('Время окончания прошло. Соберите подборку снова.')
    close()
    p.playMix(mix.rows, end ? { end, pool: [] } : null)
  }
  async function build(rule, autoplay = false) {
    if (job.current) return
    const request = new AbortController()
    job.current = request
    const selected = p.watchSelection()
    setBusy(true)
    setResult(null)
    fail('')
    report('')
    try {
      const mix = await planSense({
        input: rule, files, likedIds, journal: p.journal, settings, analyses, signal: request.signal,
      })
      if (request.signal.aborted) return
      if (autoplay && mix.rows.length && selected()) start(mix)
      else setResult({ plan: mix, files })
    } catch (e) {
      if (!request.signal.aborted) fail(e.message)
    } finally {
      if (job.current === request) {
        job.current = null
        setBusy(false)
      }
    }
  }
  useEffect(() => {
    if (preset && !settings.privateMode) build(preset, true)
    return () => {
      job.current?.abort()
      job.current = null
    }
  }, [])
  if (!files.length) return (
    <div className="empty">
      Подборки Sense работают с локальной музыкой.
      <Button primary onClick={() => go('files')}>К моим файлам</Button>
    </div>
  )
  function store(data) {
    try {
      change({ sensePresets: saveScenario(settings, data.name, data) })
      rename('')
      undo(null)
      fail('')
      report('Сценарий сохранён. Каждый запуск заново подбирает записи.')
    } catch (e) {
      fail(e.message)
    }
  }
  return (
    <div className="senseBody">
      <small>
        {settings.privateMode
          ? 'Приватный режим · без истории и сохранения сценариев'
          : 'Профиль · ' + profile.name + ' / Учитываем любимые треки, запуски и пропуски.'}
        {' '}Запрос остаётся на этом компьютере.
      </small>
      {!!saved.length && (
        <div className="senseButtons">
          {saved.map((rule) => (
            <div className="senseSaved" key={rule.name}>
              <button disabled={busy} onClick={() => { edit(rule); build(rule) }}>{rule.name}</button>
              <IconButton title={'Удалить сценарий ' + rule.name} icon={Trash2} disabled={busy}
                onClick={() => {
                  change({ sensePresets: saved.filter((s) => s.name !== rule.name) })
                  undo(rule)
                  report('')
                }} />
            </div>
          ))}
        </div>
      )}
      {removed && <button className="link" onClick={() => store(removed)}>Вернуть «{removed.name}»</button>}
      <form onSubmit={(e) => { e.preventDefault(); build(input) }}>
        <div className="senseButtons">
          {Object.entries(scenes).map(([id, scene]) => (
            <button key={id} type="button" aria-pressed={id === input.scene}
              disabled={busy} onClick={() => edit({ scene: id })}>{scene.title}</button>
          ))}
        </div>
        <small>{scenes[input.scene].hint}. Если в запросе указан сценарий или время, используем их.</small>
        <input aria-label="Запрос Sense" className="filter" disabled={busy} maxLength={180}
          value={input.query} placeholder="В дорогу на 27 минут без повторов за неделю"
          onChange={(e) => edit({ query: e.target.value })} />
        <div className="senseControls">
          <label>Минут <input type="number" min="1" max="360" required disabled={busy}
            value={input.minutes} onChange={(e) => edit({ minutes: e.target.value })} /></label>
          <Switch label="Только любимые" value={input.liked} onChange={(liked) => {
            if (!busy) edit({ liked })
          }} />
          {busy ? (
            <Button type="button" onClick={() => job.current?.abort()}>Отменить подбор</Button>
          ) : (
            <Button primary type="submit" icon={plan ? RotateCcw : AudioLines}>
              {plan ? 'Другой вариант' : 'Собрать микс'}
            </Button>
          )}
        </div>
      </form>
      <details>
        <summary>Как подбираются треки</summary>
        <p>Попробуйте «Спокойный джаз для работы на полчаса» или «Тренировка от 105 до 140 BPM». Название исполнителя можно взять в кавычки. Остальные слова ищем в тегах.</p>
        <p>Для темпа используем теги или доступный анализ записи. Чередуем исполнителей и снижаем приоритет часто пропускаемых песен. Длительность учитывает скорость и переходы. Треки играют целиком.</p>
      </details>
      {error && <div role="alert">{error}</div>}
      {message && <div role="status">{message}</div>}
      {busy && <div role="status">Подбираем треки из «Моих файлов»…</div>}
      {plan && <small>{summary(plan.spec)}</small>}
      {plan && !plan.rows.length && (
        <div role="status">
          Подходящих записей нет. Измените запрос или увеличьте время.
          {!!plan.rejected.recent && <div>Недавних записей · {plan.rejected.recent}</div>}
          {!!plan.rejected.missingBpm && <div>Без данных о темпе · {plan.rejected.missingBpm}</div>}
          {!!plan.rejected.unknownLength && <div>Без длительности · {plan.rejected.unknownLength}</div>}
        </div>
      )}
      {!!plan?.rows.length && (
        <>
          <div className="senseControls">
            <strong>Треков · {plan.rows.length} / {clock(Math.round(plan.seconds))}</strong>
            <Button primary icon={Play} onClick={() => start(plan)}>Слушать микс</Button>
            {!settings.privateMode && (
              <Button onClick={() => save(name.trim() || 'Sense · ' + scenes[plan.spec.scene].title, plan.rows)}>
                В плейлист
              </Button>
            )}
          </div>
          {plan.spec.minutes * 60 - plan.seconds > 30 && <small>Микс короче цели. Ещё один трек целиком не поместился или подходящие записи закончились.</small>}
          <Dynamics plan={plan} />
          {!settings.privateMode && (
            <div className="senseControls">
              <input className="filter" value={name} placeholder="Название сценария"
                maxLength={48} aria-label="Название сценария" onChange={(e) => rename(e.target.value)} />
              <Button icon={BookmarkPlus} disabled={!name.trim()} onClick={() => store({ ...input, name })}>
                Сохранить сценарий
              </Button>
            </div>
          )}
          <ol className="senseTracks">
            {plan.rows.map((track, i) => (
              <li key={track.id}>
                <div><strong>{track.title} · {track.artist}</strong><small>{plan.points[i].reason}</small></div>
                <small>{clock(Math.round(track.seconds))}</small>
              </li>
            ))}
          </ol>
        </>
      )}
    </div>
  )
}
