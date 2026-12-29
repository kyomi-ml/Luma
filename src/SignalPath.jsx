import { tr, uiLocale } from './uiText.mjs'
import { useEffect, useState } from 'react'
import { engine } from './player'
import { levelMode } from './dsp.mjs'
import { graphic } from './equalizerGrid.mjs'
import { effectLabel } from './SoundControls'
import { soundText as say } from './soundProfiles.mjs'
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

export function SignalPath({ p, settings }) {
  const [, refresh] = useState(0)
  useEffect(() => {
    if (!p.playing) return
    const tick = () => {
      if (!document.hidden) refresh((n) => n + 1)
    }
    const timer = setInterval(tick, 1000)
    document.addEventListener('visibilitychange', tick)
    return () => {
      clearInterval(timer)
      document.removeEventListener('visibilitychange', tick)
    }
  }, [p.playing])
  const info = engine.diagnostics()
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
        <dd>{info ? tr("Микшер Windows") : tr("Движок ещё не запущен")}</dd>
        {p.device?.name && (
          <>
            <dt>{tr("По умолчанию")}</dt>
            <dd>{p.device.name}</dd>
          </>
        )}
      </dl>
      <p className="muted">{tr("Формат записи и выходной формат могут отличаться. Конечный формат системного микшера здесь не измеряется.")}</p>
    </section>
  )
}
