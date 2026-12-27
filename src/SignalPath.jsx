import { tr, uiLocale } from './uiText.mjs'
import { useEffect, useState } from 'react'
import { engine } from './player'
import { filters, maxFilters, levelMode } from './dsp.mjs'
import { Button } from './panels'
import './signalPath.css'

const fmt = (n, digits = 1) => n.toLocaleString(uiLocale(), { maximumFractionDigits: digits })
const rateText = (n) => fmt(n / 1000, 3) + tr(' кГц')
const db = (gain) => (gain > 0 ? fmt(20 * Math.log10(gain)) + tr(' дБ') : tr('−∞ дБ'))
const levels = {
  off: 'Отключена',
  adaptive: 'По уровню',
  track: 'ReplayGain · трек',
  album: 'ReplayGain · альбом',
}

function DirectControl({ p, integration }) {
  const [confirm, ask] = useState(false)
  const blocked = !p.active?.file
    ? tr('Выберите запись WAV на этом компьютере.')
    : !p.device?.id
      ? tr('Дождитесь определения устройства Windows.')
      : p.goal
        ? tr('Сначала завершите микс на время.')
        : integration.exclusive
          ? tr('Сначала верните обычный вывод.')
          : null
  const disabled = !!blocked || integration.busy || p.loading
  return (
    <section aria-label="WASAPI Direct">
      <h3>WASAPI Direct</h3>
      <p>{tr('Одна локальная запись WAV · стерео PCM 16, 24 или 32 бита. Исходная частота, без эффектов и автоперехода.')}</p>
      {blocked && <p className="muted">{blocked}</p>}
      {confirm && !disabled ? (
        <>
          <p role="status">{tr('Убавьте громкость на наушниках или усилителе. Микшер Windows обходится. Стартовый уровень не выше 25 %.')}</p>
          <p><bdi>{p.active.title}</bdi> · <bdi>{p.device.name}</bdi></p>
          <div className="hrow">
            <Button onClick={() => ask(false)}>{tr('Отмена')}</Button>
            <Button primary onClick={() => { ask(false); p.startDirect() }}>{tr('Начать прямой вывод')}</Button>
          </div>
        </>
      ) : (
        <Button disabled={disabled} onClick={() => ask(true)}>{tr('Подготовить WASAPI Direct')}</Button>
      )}
    </section>
  )
}

function DirectStatus({ p }) {
  const { wave, format, loading, playing, gain } = p.direct
  return (
    <section className="signalPath" aria-label={tr('Путь сигнала')}>
      <h3>{tr('Путь сигнала')} · WASAPI Direct</h3>
      <p role="status">{loading ? tr('Проверяем WAV и устройство…') : playing ? tr('Запущен') : tr('Пауза')}</p>
      <Button onClick={p.stopDirect}>{tr('Остановить WASAPI Direct')}</Button>
      {format && wave && (
        <dl>
          <dt>{tr('Источник')}</dt>
          <dd>WAV · {rateText(wave.rate)} · {wave.valid}{tr(' бит')}</dd>
          <dt>{tr('Устройство')}</dt>
          <dd>{format.device || tr('Устройство WASAPI')}</dd>
          <dt>{tr('Согласованный PCM')}</dt>
          <dd>{rateText(format.rate)} · {format.valid}{tr(' бит')}{format.valid !== format.bits && tr(' в ') + format.bits}{tr(' · стерео')}</dd>
          <dt>{tr('Буфер / период')}</dt>
          <dd>{format.frames}{tr(' кадров · ')}{fmt(format.periodMs, 2)}{tr(' мс')}</dd>
          <dt>{tr('Обработка')}</dt>
          <dd>{gain === undefined ? tr('Ожидание') : gain === 1 ? tr('Без изменения уровня PCM') : tr('Громкость плеера') + ' · ' + fmt(gain * 100, 1) + ' %'}</dd>
        </dl>
      )}
      <p>{tr('Регулятор плеера меняет уровень PCM. Обработка Web Audio и переходы отключены. Пауза дольше пяти минут освобождает устройство.')}</p>
    </section>
  )
}

export function SignalPath({ p, settings, integration }) {
  const [, refresh] = useState(0)
  useEffect(() => {
    if (p.direct || (!p.playing && !integration.exclusive)) return
    const tick = () => {
      if (!document.hidden) refresh((n) => n + 1)
    }
    const timer = setInterval(tick, 1000)
    document.addEventListener('visibilitychange', tick)
    return () => {
      clearInterval(timer)
      document.removeEventListener('visibilitychange', tick)
    }
  }, [p.playing, integration.exclusive, !!p.direct])
  if (p.direct) return <DirectStatus p={p} />
  const info = engine.diagnostics()
  const route = info?.output
  const fmtOut = route?.format
  const eq = p.eq
  const effects = [
    p.profile ?? eq.profile,
    eq.gains.some((gain, i) => gain && (eq.bands === 12 || i % 2 === 0)) && 'EQ',
    info?.filters > 0 && 'PEQ × ' + info.filters,
    p.center !== 0 && tr('Центр ') + p.center + ' %',
    !!eq.bass && tr('Бас'),
    eq.level && tr('Компрессор'),
    eq.orbit && '8D',
    settings.slowed ? tr('Реверберация') : eq.effect !== 'Без эффекта' && tr(eq.effect),
    eq.limiter && tr('Лимитер'),
    !!info?.pitch && tr('Тональность ') + info.pitch,
  ].filter(Boolean)
  const fallback = info?.level === 'adaptive' && ['track', 'album'].includes(levelMode(settings))
  return (
    <>
    <DirectControl p={p} integration={integration} key={JSON.stringify([p.active?.file, p.device?.id])} />
    <section className="signalPath" aria-label={tr("Путь сигнала")}>
      <h3>{tr("Путь сигнала")}</h3>
      <dl>
        <dt>{tr("Источник")}</dt>
        <dd>{p.tag || (p.loading ? tr('Загрузка…') : tr('Нет активной записи'))}</dd>
        {info && (
          <>
            <dt>Web Audio</dt>
            <dd>
              {rateText(info.rate)} · Float32 · {fmt(info.rateFactor, 2)}×
              {info.state !== 'running' && tr(" · пауза")}
            </dd>
            <dt>{tr("Нормализация")}</dt>
            <dd>
              {tr(levels[info.level]) || tr("Ожидание")}
              {info.level && info.level !== 'off' && ' · ' + db(info.gain)}
              {fallback && tr(" · нет тега")}
            </dd>
            <dt>{tr("Обработка")}</dt>
            <dd>{effects.join(' · ') || tr("Нет активных эффектов")}</dd>
            <dt>{tr("Предусиление EQ")}</dt>
            <dd>{fmt(info.preamp)}{tr(" дБ")}</dd>
            <dt>{tr("Громкость плеера")}</dt>
            <dd>
              {fmt(100 * info.volume, 0)} % · {db(info.volume)}
            </dd>
          </>
        )}
        <dt>{tr("Вывод")}</dt>
        <dd>
          {integration.busy
            ? tr("Переключение…")
            : route
              ? 'WASAPI Exclusive'
              : info?.mutedSink
                ? tr("Вывод отключён")
                : info
                  ? tr("Микшер Windows")
                  : tr("Движок ещё не запущен")}
        </dd>
        {route ? (
          <>
            <dt>{tr("Устройство")}</dt>
            <dd>{fmtOut.device || tr("Устройство WASAPI")}</dd>
            <dt>{tr("Согласованный PCM")}</dt>
            <dd>
              {rateText(fmtOut.rate)} · {fmtOut.valid}{tr(" бит")}{fmtOut.valid !== fmtOut.bits && tr(" в ") + fmtOut.bits}{tr(" · стерео")}</dd>
            <dt>{tr("Буфер / период")}</dt>
            <dd>
              {fmtOut.frames}{tr(" кадров · ")}{fmt(fmtOut.periodMs, 2)}{tr(" мс")}</dd>
            <dt>{tr("Поток")}</dt>
            <dd>{route.running ? tr("Запущен") : tr("Ожидает первый буфер")}</dd>
            <dt>{tr("Блоки PCM")}</dt>
            <dd>{tr("Принято службой ")}{fmt(route.accepted)}{tr(" · пропущено ")}{fmt(route.dropped)}
            </dd>
          </>
        ) : (
          p.device?.name && (
            <>
              <dt>{tr("По умолчанию")}</dt>
              <dd>{p.device.name}</dd>
            </>
          )
        )}
      </dl>
      <p className="muted">
        {route
          ? tr("Формат согласован с WASAPI после обработки в Web Audio. Период буфера не равен полной задержке.")
          : tr("Формат записи и выходной формат могут отличаться. Конечный формат системного микшера здесь не измеряется.")}
      </p>
    </section>
    </>
  )
}

export function ParametricEQ({ eq, change }) {
  const rows = filters(eq.peq)
  const set = (index, key, value) =>
    change({ peq: rows.map((row, i) => (i === index ? { ...row, [key]: value } : row)) })
  return (
    <details className="parametricEQ">
      <summary>{tr("Параметрический эквалайзер · ")}{rows.length}{tr(" из ")}{maxFilters}
      </summary>
      {rows.map((row, i) => (
        <fieldset key={i}>
          <legend>{tr("Полоса ")}{i + 1}</legend>
          {[
            ['hz', 'Частота', 20, 20000, 1, 'Гц'],
            ['db', 'Усиление', -12, 12, 0.1, 'дБ'],
            ['q', 'Добротность Q', 0.1, 12, 0.1, ''],
          ].map(([key, title, min, max, step, unit]) => (
            <label key={key}>
              <span>{tr(title)}</span>
              <input
                aria-label={tr(title) + tr(" · полоса ") + (i + 1)}
                type="range"
                min={min}
                max={max}
                step={step}
                value={row[key]}
                onChange={(e) => set(i, key, +e.target.value)}
              />
              <output>
                {fmt(row[key])} {tr(unit)}
              </output>
            </label>
          ))}
          <button
            type="button"
            className="link"
            onClick={() => change({ peq: rows.filter((_, n) => n !== i) })}
          >{tr("Убрать полосу ")}{i + 1}
          </button>
        </fieldset>
      ))}
      {rows.length < maxFilters && (
        <button
          type="button"
          className="link"
          onClick={() => change({ peq: [...rows, { hz: 1000, db: 0, q: 1 }] })}
        >{tr("Добавить полосу")}</button>
      )}
      <small>{tr("Чем выше Q, тем уже полоса. Автоматическое предусиление учитывает усиление дополнительных полос.")}</small>
    </details>
  )
}
