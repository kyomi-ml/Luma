import { tr, uiLocale } from './uiText.mjs'
import { useEffect, useState } from 'react'
import { engine } from './player'
import { levelMode } from './dsp.mjs'
import { graphic } from './equalizerGrid.mjs'
import { effectLabel } from './SoundControls'
import { soundText as say } from './soundProfiles.mjs'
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
  lufs: 'LUFS',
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
          <dt>{say('Выбрано', 'Requested')}</dt>
          <dd>{p.device?.name || tr('Устройство WASAPI')}</dd>
          <dt>{say('Фактический выход', 'Actual output')}</dt>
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
    graphic(eq).gains.some((v) => v) && 'EQ × ' + graphic(eq).size,
    info?.filters > 0 && 'PEQ × ' + info.filters,
    !!eq.bass && tr('Бас'),
    eq.level && tr('Компрессор'),
    eq.orbit && '8D',
    settings.slowed ? tr('Реверберация') : eq.effect !== 'Без эффекта' && effectLabel(eq.effect),
    eq.mono ? say('Моно', 'Mono') : eq.width != null && eq.width !== 1 && say('Ширина', 'Width') + ' ' + fmt(eq.width * 100) + '%',
    !!eq.balance && say('Баланс', 'Balance') + ' ' + fmt(eq.balance * 100) + '%',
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
              {info.level === 'lufs' && ' · ' + (settings.lufsTarget ?? -16) + ' LUFS'}
              {info.level === 'adaptive' && levelMode(settings) === 'lufs' && say(' · пока нет измерения', ' · no measurement yet')}
            </dd>
            <dt>{tr("Обработка")}</dt>
            <dd>{effects.join(' · ') || tr("Нет активных эффектов")}</dd>
            <dt>{tr("Предусиление EQ")}</dt>
            <dd>{fmt(info.preamp)}{tr(" дБ")}</dd>
            <dt>{tr("Громкость плеера")}</dt>
            <dd>
              {fmt(100 * info.volume, 0)} % · {db(info.volume)}
              {info.sleep < 0.999 && ' · ' + say('Таймер сна', 'Sleep timer') + ' × ' + fmt(info.sleep, 2)}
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
        {info?.route && <>
          <dt>{say('Выбрано', 'Requested')}</dt>
          <dd>WASAPI Exclusive{info.route.requested && ' · ' + info.route.requested}</dd>
        </>}
        {route ? (
          <>
            <dt>{say('Фактический выход', 'Actual output')}</dt>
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
              {info && <><dt>{say('Фактический выход', 'Actual output')}</dt>
                <dd>{info.mutedSink || info.route?.failed
                  ? tr('Вывод отключён') : say('Микшер Windows · устройство не подтверждено', 'Windows mixer · endpoint unconfirmed')}</dd></>}
            </>
          )
        )}
      </dl>
      {info?.route?.fallback && !route && <p role="status">{say('WASAPI Exclusive недоступен. Используется резервный вывод через микшер Windows.',
        'WASAPI Exclusive unavailable. Using the Windows mixer as fallback.')}</p>}
      {info?.route?.failed && !route && <p role="status">{say('Не удалось восстановить звук. Проверьте устройство и перезапустите плеер.',
        'Could not restore audio. Check the output and restart the player.')}</p>}
      <p className="muted">
        {route
          ? tr("Формат согласован с WASAPI после обработки в Web Audio. Период буфера не равен полной задержке.")
          : tr("Формат записи и выходной формат могут отличаться. Конечный формат системного микшера здесь не измеряется.")}
      </p>
    </section>
    </>
  )
}
