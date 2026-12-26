import { useEffect, useState } from 'react'
import { engine } from './player'
import { filters, maxFilters, levelMode } from './dsp.mjs'
import './signalPath.css'

const fmt = (n, digits = 1) => n.toLocaleString('ru', { maximumFractionDigits: digits })
const rateText = (n) => fmt(n / 1000, 3) + ' кГц'
const db = (gain) => (gain > 0 ? fmt(20 * Math.log10(gain)) + ' дБ' : '−∞ дБ')
const levels = {
  off: 'Отключена',
  adaptive: 'По уровню',
  track: 'ReplayGain · трек',
  album: 'ReplayGain · альбом',
}

export function SignalPath({ p, settings, integration }) {
  const [, refresh] = useState(0)
  useEffect(() => {
    if (!p.playing && !integration.exclusive) return
    const tick = () => {
      if (!document.hidden) refresh((n) => n + 1)
    }
    const timer = setInterval(tick, 1000)
    document.addEventListener('visibilitychange', tick)
    return () => {
      clearInterval(timer)
      document.removeEventListener('visibilitychange', tick)
    }
  }, [p.playing, integration.exclusive])
  const info = engine.diagnostics()
  const route = info?.output
  const fmtOut = route?.format
  const eq = p.eq
  const effects = [
    p.profile ?? eq.profile,
    eq.gains.some((gain, i) => gain && (eq.bands === 12 || i % 2 === 0)) && 'EQ',
    info?.filters > 0 && 'PEQ × ' + info.filters,
    p.center !== 0 && 'Центр ' + p.center + ' %',
    !!eq.bass && 'Бас',
    eq.level && 'Компрессор',
    eq.orbit && '8D',
    settings.slowed ? 'Реверберация' : eq.effect !== 'Без эффекта' && eq.effect,
    eq.limiter && 'Лимитер',
    !!info?.pitch && 'Тональность ' + info.pitch,
  ].filter(Boolean)
  const fallback = info?.level === 'adaptive' && ['track', 'album'].includes(levelMode(settings))
  return (
    <section className="signalPath" aria-label="Путь сигнала">
      <h3>Путь сигнала</h3>
      <dl>
        <dt>Источник</dt>
        <dd>{p.tag || (p.loading ? 'Загрузка…' : 'Нет активной записи')}</dd>
        {info && (
          <>
            <dt>Web Audio</dt>
            <dd>
              {rateText(info.rate)} · Float32 · {fmt(info.rateFactor, 2)}×
              {info.state !== 'running' && ' · пауза'}
            </dd>
            <dt>Нормализация</dt>
            <dd>
              {levels[info.level] || 'Ожидание'}
              {info.level && info.level !== 'off' && ' · ' + db(info.gain)}
              {fallback && ' · нет тега'}
            </dd>
            <dt>Обработка</dt>
            <dd>{effects.join(' · ') || 'Нет активных эффектов'}</dd>
            <dt>Предусиление EQ</dt>
            <dd>{fmt(info.preamp)} дБ</dd>
            <dt>Громкость плеера</dt>
            <dd>
              {fmt(100 * info.volume, 0)} % · {db(info.volume)}
            </dd>
          </>
        )}
        <dt>Вывод</dt>
        <dd>
          {integration.busy
            ? 'Переключение…'
            : route
              ? 'WASAPI Exclusive'
              : info?.mutedSink
                ? 'Вывод отключён'
                : info
                  ? 'Микшер Windows'
                  : 'Движок ещё не запущен'}
        </dd>
        {route ? (
          <>
            <dt>Устройство</dt>
            <dd>{fmtOut.device || 'Устройство WASAPI'}</dd>
            <dt>Согласованный PCM</dt>
            <dd>
              {rateText(fmtOut.rate)} · {fmtOut.valid} бит
              {fmtOut.valid !== fmtOut.bits && ' в ' + fmtOut.bits} · стерео
            </dd>
            <dt>Буфер / период</dt>
            <dd>
              {fmtOut.frames} кадров · {fmt(fmtOut.periodMs, 2)} мс
            </dd>
            <dt>Поток</dt>
            <dd>{route.running ? 'Запущен' : 'Ожидает первый буфер'}</dd>
            <dt>Блоки PCM</dt>
            <dd>
              Принято службой {fmt(route.accepted)} · пропущено {fmt(route.dropped)}
            </dd>
          </>
        ) : (
          p.device?.name && (
            <>
              <dt>По умолчанию</dt>
              <dd>{p.device.name}</dd>
            </>
          )
        )}
      </dl>
      <p className="muted">
        {route
          ? 'Формат согласован с WASAPI после обработки в Web Audio. Период буфера не равен полной задержке.'
          : 'Формат записи и выходной формат могут отличаться. Конечный формат системного микшера здесь не измеряется.'}
      </p>
    </section>
  )
}

export function ParametricEQ({ eq, change }) {
  const rows = filters(eq.peq)
  const set = (index, key, value) =>
    change({ peq: rows.map((row, i) => (i === index ? { ...row, [key]: value } : row)) })
  return (
    <details className="parametricEQ">
      <summary>
        Параметрический эквалайзер · {rows.length} из {maxFilters}
      </summary>
      {rows.map((row, i) => (
        <fieldset key={i}>
          <legend>Полоса {i + 1}</legend>
          {[
            ['hz', 'Частота', 20, 20000, 1, 'Гц'],
            ['db', 'Усиление', -12, 12, 0.1, 'дБ'],
            ['q', 'Добротность Q', 0.1, 12, 0.1, ''],
          ].map(([key, title, min, max, step, unit]) => (
            <label key={key}>
              <span>{title}</span>
              <input
                aria-label={title + ' · полоса ' + (i + 1)}
                type="range"
                min={min}
                max={max}
                step={step}
                value={row[key]}
                onChange={(e) => set(i, key, +e.target.value)}
              />
              <output>
                {fmt(row[key])} {unit}
              </output>
            </label>
          ))}
          <button
            type="button"
            className="link"
            onClick={() => change({ peq: rows.filter((_, n) => n !== i) })}
          >
            Убрать полосу {i + 1}
          </button>
        </fieldset>
      ))}
      {rows.length < maxFilters && (
        <button
          type="button"
          className="link"
          onClick={() => change({ peq: [...rows, { hz: 1000, db: 0, q: 1 }] })}
        >
          Добавить полосу
        </button>
      )}
      <small>
        Чем выше Q, тем уже полоса. Автоматическое предусиление учитывает усиление дополнительных полос.
      </small>
    </details>
  )
}
