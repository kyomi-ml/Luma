import { tr, trStatus } from './uiText.mjs'
import { ModelManager } from './Models'
import { SignalPath } from './SignalPath'
import manifest from '../package.json' with { type: 'json' }
import { useEffect, useState, useRef } from 'react'
import {
  UserRound,
  Headphones,
  SlidersVertical,
  WandSparkles,
  Mic2,
  Play,
  Paintbrush,
  Activity,
  MonitorSmartphone,
  Database,
  ArrowLeft,
  ScanLine,
  Music2,
  ListMusic,
  Check,
  AudioLines,
} from 'lucide-react'
import { Button, Equalizer, Switch } from './panels'
import { GlassLayer } from './components/liquid-glass/glass-layer'
import { StemControls, PresenceSettings } from './collection'
import { call, engine, clock } from './player'
import { bindNames, defaultKeys, preferences } from './preferences.mjs'
import { localContinuation } from './queuePlan.mjs'
import { WidgetManager } from './Widgets'
import { automaticUpdates, releaseRepo, sound } from './events'
import { note } from './analysis.mjs'
import profiles from './profiles.json'
const sections = [
  ['account', 'Аккаунт', UserRound],
  ['audio', 'Звук', Headphones],
  ['eq', 'Эквалайзер', SlidersVertical],
  ['fx', 'Эффекты', WandSparkles],
  ['vocal', 'Вокал', Mic2],
  ['play', 'Воспроизведение', Play],
  ['look', 'Интерфейс', Paintbrush],
  ['eco', 'Производительность', Activity],
  ['connect', 'Интеграции', MonitorSmartphone],
  ['data', 'Хранилище', Database],
]
const topic = {
  account: 'яндекс войти профиль перенос приватный оригиналы',
  audio: 'качество выход наушники устройство громкость',
  eq: 'eq частоты калибровка слух полосы',
  fx: '8d тональность усиление баса нормализация эхо',
  vocal: 'дорожки голос инструментал разделение',
  play: 'очередь позиция переход тишина ритм пауза автосведение автопродолжение свои файлы коллекция каталог',
  look: 'прозрачность анимация фон обложки осциллограмма трей звуки виджеты расширения главная json язык русский английский',
  eco: 'экономичный режим память',
  connect: 'горячие клавиши управление телефон discord',
  data: 'модели вокал перевод кэш обновления версия приложение экспорт импорт резервные копии восстановить резервная копия бэкап MSI GitHub',
}
export function SettingsRail({ tab, select, back }) {
  const [query, filter] = useState('')
  const visible = sections.filter(([key, title]) =>
    (title + ' ' + topic[key] + ' ' + tr(title) + ' ' + tr(topic[key])).toLowerCase().includes(query.trim().toLowerCase()),
  )
  return (
    <aside className="panel prefsNav">
      <button className="prefsBack" onClick={back}>
        <ArrowLeft />{tr(" В плеер")}</button>
      <input
        type="search"
        className="filter"
        value={query}
        aria-label={tr("Поиск настроек")}
        placeholder={tr("Поиск настроек")}
        onChange={(e) => filter(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && visible.length) select(visible[0][0])
        }}
      />
      <nav aria-label={tr("Настройки")}>
        {!visible.length && <p className="muted">{tr("Раздел не найден")}</p>}
        {visible.map(([key, title, Icon]) => (
          <button
            key={key}
            aria-current={tab === key ? 'page' : undefined}
            onClick={() => select(key)}
            className={tab === key ? 'current' : ''}
          >
            {tab === key && (
              <span className="selectedGlass" data-glass-host="">
                <GlassLayer material="clear" tint={0.35} swell={false} pull={false} />
              </span>
            )}
            <Icon />
            {tr(title)}
          </button>
        ))}
      </nav>
    </aside>
  )
}
function Level({ title, value, min = 0, max = 1, step = 0.01, unit = '', update }) {
  return (
    <label className="field">
      {tr(title)}
      <span className="hrow level">
        <input
          aria-label={tr(title)}
          type="range"
          min={min}
          max={max}
          step={step}
          value={value}
          onChange={(e) => update(+e.target.value)}
          style={{ '--fill': ((value - min) / (max - min)) * 100 + '%' }}
        />
        <output>
          {unit === '%' ? Math.round(value * 100) : value}
          {unit}
        </output>
      </span>
    </label>
  )
}
function Calibration({ p, notice }) {
  const [idx, step] = useState(-1),
    [values, set] = useState([])
  const source = useRef(),
    clip = useRef()
  useEffect(
    () => () => {
      source.current?.stop()
    },
    [],
  )
  async function listen() {
    try {
      const ctx = engine.ctx
      await ctx.resume()
      clip.current ??= await ctx.decodeAudioData(await (await fetch('/sounds/glass_soft.mp3')).arrayBuffer())
      source.current?.stop()
      const filter = ctx.createBiquadFilter(),
        gain = ctx.createGain(),
        node = ctx.createBufferSource()
      node.buffer = clip.current
      node.loop = true
      filter.type = 'bandpass'
      filter.frequency.value = [125, 500, 2000, 8000][idx]
      filter.Q.value = 1.5
      gain.gain.value = 0.18 * Math.min(0.6, p.volume)
      node.connect(filter).connect(gain).connect(ctx.destination)
      node.start()
      node.stop(ctx.currentTime + 1)
      node.onended = () => {
        node.disconnect()
        filter.disconnect()
        gain.disconnect()
      }
      source.current = node
    } catch {
      notice(tr("Не удалось включить образец"))
    }
  }
  function answer(v) {
    const list = [...values, v]
    set(list)
    source.current?.stop()
    if (idx === 3) {
      p.setEq({ ...p.eq, bands: 12, gains: list.flatMap((n) => [n, n, n]) })
      step(-1)
      notice(tr("Персональная коррекция применена"))
    } else step(idx + 1)
  }
  return (
    <div className="calibrate">
      <h3>{tr("Персональная коррекция")}</h3>
      {idx < 0 ? (
        <>
          <p>{tr("Оцените комфортную громкость четырёх полос на одном звуке. Это настройка по предпочтениям.")}</p>
          <Button
            onClick={() => {
              step(0)
              set([])
            }}
          >{tr("Начать тест")}</Button>
        </>
      ) : (
        <>
          <p>
            {idx + 1} / 4 · {[125, 500, 2000, 8000][idx]}{tr(" Гц")}</p>
          <div className="actions hrow">
            <Button onClick={listen}>{tr("Послушать")}</Button>
            {['Тихо', 'Комфортно', 'Громко'].map((s, i) => (
              <button key={s} onClick={() => answer(3 - i * 3)}>
                {s}
              </button>
            ))}
            <button onClick={() => step(-1)}>{tr("Отмена")}</button>
          </div>
        </>
      )}
    </div>
  )
}
function Remote({ notice }) {
  const [state, set] = useState({ addresses: [] }),
    [ip, choose] = useState(''),
    [qr, draw] = useState(''),
    [busy, wait] = useState(false)
  const refresh = () =>
    call('remoteStatus').then((x) => {
      set(x)
      choose(x.addresses[0] || '')
    })
  useEffect(() => {
    refresh()
    return window.music.events((e) => {
      if (e === 'remoteExpired') refresh()
    })
  }, [])
  useEffect(() => {
    let alive = true
    draw('')
    if (state.current)
      import('qrcode').then(async (q) => {
        const src = await q.default.toDataURL(state.current, { width: 212, margin: 2 })
        if (alive) draw(src)
      })
    return () => {
      alive = false
    }
  }, [state.current])
  return (
    <>
      <h3>{tr("Пульт на телефоне")}</h3>
      <p>{tr("Только для доверенной домашней сети. Управление по HTTP, без передачи музыки и аккаунта. Ссылка действует один час.")}</p>
      <div className="field">
        {state.current ? (
          tr('Пульт подключён')
        ) : ip ? (
          <select value={ip} onChange={(e) => choose(e.target.value)}>
            {state.addresses.map((a) => (
              <option key={a}>{a}</option>
            ))}
          </select>
        ) : (
          <button onClick={refresh}>{tr("Проверить сеть")}</button>
        )}
        <Button
          disabled={busy || (!ip && !state.current)}
          onClick={async () => {
            wait(true)
            try {
              const current = await call('remote', state.current ? null : ip)
              set({ ...state, current })
            } catch (e) {
              notice(e.message)
            } finally {
              wait(false)
            }
          }}
        >
          {state.current ? tr("Отключить") : tr("Показать QR")}
        </Button>
      </div>
      {qr && <img className="remoteCode" alt={tr("QR для управления плеером")} src={qr} />}
    </>
  )
}
function Keys({ settings, change, notice }) {
  const [keys, set] = useState(settings.keys || defaultKeys)
  return (
    <>
      <h3>{tr("Глобальные клавиши")}</h3>
      <Switch
        label={tr("Управлять из других приложений")}
        value={settings.keysOn}
        onChange={(keysOn) => change({ keysOn })}
      />
      {Object.entries(bindNames).map(([k, label]) => (
        <label key={k} className="field">
          {label}
          <input
            aria-label={label}
            className="filter"
            value={keys[k] || ''}
            readOnly
            onKeyDown={(e) => {
              if (e.code === 'Tab') return
              e.preventDefault()
              if (e.key === 'Backspace') set({ ...keys, [k]: '' })
              else if (
                (e.altKey || e.ctrlKey || e.metaKey) &&
                !['Control', 'Alt', 'Shift', 'Meta'].includes(e.key)
              )
                set({
                  ...keys,
                  [k]: [
                    e.ctrlKey && 'Ctrl',
                    e.altKey && 'Alt',
                    e.metaKey && 'Super',
                    e.shiftKey && 'Shift',
                    e.code.replace(/^Key|^Arrow/, ''),
                  ]
                    .filter(Boolean)
                    .join('+'),
                })
            }}
          />
        </label>
      ))}
      <Button
        onClick={async () => {
          try {
            await call('hotkeys', keys)
            change({ keys, keysOn: true })
            notice(tr("Сочетания настроены"))
          } catch (e) {
            if (settings.keysOn) await call('hotkeys', settings.keys || defaultKeys).catch(() => {})
            notice(e.message)
          }
        }}
      >{tr("Применить клавиши")}</Button>
    </>
  )
}
export function Tools({ p, analysis }) {
  const { info, analyse, cancel, status } = analysis
  return (
    <>
      <div className="field">
        <span>{info ? (info.bpm || '—') + ' BPM · ' + note(info.key) : tr("Темп и тональность")}</span>
        <Button
          disabled={!p.duration}
          onClick={() => {
            if (status) cancel()
            else void analyse()
          }}
        >
          {status ? tr("Отменить") : tr("Анализ трека")}
        </Button>
      </div>
      {status && <p role="status">{trStatus(status)}</p>}
      <div className="field">
        <span>{tr("Повтор A–B")}</span>
        <div className="actions hrow">
          <button disabled={!p.duration} onClick={() => p.setLoop({ a: p.elapsed })}>
            A · {clock(p.loop.a || 0)}
          </button>
          <button
            disabled={p.loop.a == null || p.elapsed - p.loop.a < 0.3}
            onClick={() => p.setLoop({ ...p.loop, b: p.elapsed })}
          >
            B · {p.loop.b ? clock(p.loop.b) : '—'}
          </button>
          <button disabled={p.loop.a == null} onClick={() => p.setLoop({})}>{tr("Сброс")}</button>
        </div>
      </div>
      <div className="field">{tr("До 24 треков от текущего")}<Button
          disabled={!p.duration || p.queue.length - p.index < 2 || !!status}
          onClick={() => analyse(true)}
        >{tr("Свести очередь")}</Button>
      </div>
    </>
  )
}
function ReleaseUpdates({ settings, change }) {
  const [checking, setChecking] = useState(false)
  const [release, setRelease] = useState(null)
  const [error, setError] = useState('')
  async function check() {
    if (checking) return
    setChecking(true)
    setError('')
    setRelease(null)
    try {
      setRelease(await call('checkVersion'))
    } catch (e) {
      setError(e.message)
    } finally {
      setChecking(false)
    }
  }
  async function open(kind) {
    setError('')
    try {
      if (release?.sha256) await call('open', kind, release.latest)
      else await call('open', 'releases')
    } catch (e) {
      setError(e.message)
    }
  }
  return (
    <>
      <h3>{tr('Обновления')}</h3>
      <Switch
        label={tr('Проверять обновления при запуске и раз в сутки')}
        value={automaticUpdates(settings)}
        onChange={(updates) => change({ updates, repo: releaseRepo })}
      />
      <p>{tr('Плеер проверяет версию на GitHub. Загрузка и установка MSI начинаются только по вашему выбору.')}</p>
      <div className="hrow actions">
        <Button onClick={check} disabled={checking}>{tr('Проверить обновления')}</Button>
        <Button onClick={() => open('releases')}>{tr('Релиз на GitHub')}</Button>
      </div>
      {checking && <p role="status">{tr('Проверяю обновления…')}</p>}
      {error && <p role="alert">{trStatus(error)}</p>}
      {release && (
        <p role="status">
          {release.update ? tr('Доступна версия ') + release.latest : tr('Новых версий не найдено')}
        </p>
      )}
      {release?.sha256 && (
        <>
          <div className="hrow actions">
            <Button primary onClick={() => open('msi')}>{tr('Скачать MSI x64')}</Button>
            <span>noctlume {release.latest} · {Math.ceil(release.size / 1048576)}{tr(' МБ')}</span>
          </div>
          <p>{tr('Сверьте SHA-256 файла перед запуском. Для выхода из плеера выберите «Выйти» в меню значка noctlume в трее. Затем запустите скачанный MSI.')}</p>
          <label className="field">
            SHA-256
            <input className="filter grow" readOnly value={release.sha256} onFocus={(e) => e.target.select()} />
          </label>
        </>
      )}
    </>
  )
}

export function Preferences(props) {
  const {
    tab,
    p,
    settings: s,
    change,
    notice,
    integration,
    stems,
    go,
    analysis,
    accountView,
    lookView,
    quality,
    cacheView,
    speed,
  } = props
  const toggle = (label, key, initial = false) => (
    <Switch label={label} value={s[key] ?? initial} onChange={(v) => change({ [key]: v })} />
  )
  const patch = (key, v) => p.setEq({ ...p.eq, [key]: v })
  const [, , Icon] = sections.find((o) => o[0] === tab)
  const profilesList = Object.keys(profiles)
  const select = (value, fn) => (
    <select aria-label={tr("Профиль наушников")} value={value || ''} onChange={(e) => fn(e.target.value)}>
      <option value="">{tr("Без коррекции")}</option>
      {profilesList.map((v) => (
        <option key={v}>{v}</option>
      ))}
    </select>
  )
  return (
    <div className="preferences">
      <div className="prefHeading">
        <span className="prefGlyph">
          <Icon />
        </span>
        <div>
          <small>{tr("Настройки")}</small>
          <h1>{tr(sections.find((o) => o[0] === tab)[1])}</h1>
        </div>
      </div>
      <div className="panel prefBody" key={tab}>
        {tab === 'account' && (
          <>
            {accountView}
            {toggle(tr("Приватное прослушивание"), 'privateMode')}
            <p>{tr("В приватном режиме плеер не записывает новую историю, очередь и позицию. Автоматический обмен с облаком и статус Discord приостановлены. Запросы к Яндексу продолжаются.")}</p>
            {toggle(tr("Подмены и оригиналы"), 'originals')}
          </>
        )}
        {tab === 'audio' && (
          <>
            <h3>{tr("Устройство Windows")}</h3>
            <div className="field">{p.device?.name || tr("Определение устройства…")}</div>
            <label className="field">{tr("Коррекция наушников")}{select(p.profile ?? p.eq.profile, (v) => {
                if (p.profile !== undefined) change({ outputs: { ...s.outputs, [p.device.id]: v } })
                else patch('profile', v)
              })}
            </label>
            {p.device?.id && (
              <Switch
                label={tr("Запомнить профиль для этого устройства")}
                value={p.profile !== undefined}
                onChange={p.rememberOutput}
              />
            )}
            <p>{tr("Профиль запоминает коррекцию, эквалайзер, баланс вокала и громкость. На новом выходе громкость при переключении ограничена 25 %.")}</p>
            {toggle(tr("Пауза при отключении или смене устройства"), 'pauseDisconnect')}
            <h3>{tr("Источник")}</h3>
            {quality}
            <h3>WASAPI Exclusive</h3>
            <p>{tr("Занимает устройство до отключения. Звук проходит через эффекты плеера. Сначала убавьте громкость.")}</p>
            <Button disabled={integration.busy || !!p.direct} onClick={() => integration.toggle(!integration.exclusive)}>
              {p.direct ? 'WASAPI Direct' : integration.busy
                ? tr("Переключение…")
                : integration.exclusive
                  ? tr("Вернуть обычный вывод")
                  : tr("Включить WASAPI Exclusive")}
            </Button>
            <SignalPath p={p} settings={s} integration={integration} />
          </>
        )}
        {tab === 'eq' && (
          <>
            <Equalizer player={p} />
            <Calibration p={p} notice={notice} />
          </>
        )}
        {tab === 'fx' && (
          <>
            {p.active && (
              <Switch
                label={tr("Отдельные эффекты и EQ · ") + p.active.title}
                value={!!p.specific}
                onChange={p.toggleEq}
              />
            )}
            <Switch label={tr("Объёмный звук 8D")} value={p.eq.orbit} onChange={(x) => patch('orbit', x)} />
            {toggle('Slowed + Reverb', 'slowed')}
            {toggle(tr("Нормализация громкости"), 'normalize')}
            {s.normalize && (
              <label className="field">{tr("Режим нормализации")}<select value={s.replayGain || 'adaptive'} onChange={(e) => change({ replayGain: e.target.value })}>
                  <option value="adaptive">{tr("По уровню записи")}</option>
                  <option value="track">{tr("ReplayGain · трек")}</option>
                  <option value="album">{tr("ReplayGain · альбом")}</option>
                </select>
              </label>
            )}
            <p>{tr("ReplayGain использует теги локальных файлов. Если нет тега альбома, берётся тег трека. Без подходящего тега плеер подстраивается по уровню записи. Усиление ограничено 6 дБ.")}</p>
            <Switch label={tr("Компрессор динамики")} value={p.eq.level} onChange={(x) => patch('level', x)} />
            <Level
              title={tr("Усиление баса")}
              min={0}
              max={12}
              step={1}
              value={p.eq.bass || 0}
              update={(n) => patch('bass', n)}
              unit=" дБ"
            />
            <Level
              title={tr("Тональность")}
              min={-12}
              max={12}
              step={1}
              value={p.eq.pitch || 0}
              update={(n) => patch('pitch', n)}
              unit=" пт"
            />
            {speed}
          </>
        )}
        {tab === 'vocal' && (
          <>
            <StemControls p={p} stems={stems} />
            <div className="field">{tr("Полноэкранный текст")}<Button onClick={() => go({ kind: 'live', karaoke: true })}>{tr("Караоке")}</Button>
            </div>
          </>
        )}
        {tab === 'play' && (
          <>
            {toggle(tr("Восстанавливать позицию при запуске"), 'resume', true)}
            {toggle(tr("Продолжать музыку после конца очереди"), 'autoplay')}
            <label className="field">{tr("После локального трека")}<select
                disabled={!s.autoplay}
                value={localContinuation(s)}
                onChange={(e) => change({ localContinuation: e.target.value })}
              >
                <option value="stop">{tr("Стоп")}</option>
                <option value="library">{tr("Своя коллекция")}</option>
                <option value="catalog">{tr("Каталог")}</option>
              </select>
            </label>
            <p>
              {!s.autoplay
                ? tr("Автопродолжение выключено для всех источников.")
                : localContinuation(s) === 'library'
                  ? tr("Выберем из «Моих файлов» трек вне очереди. Сначала ищем того же исполнителя, затем тот же жанр. Если записей нет, остановимся.")
                  : localContinuation(s) === 'catalog'
                    ? tr("После последнего файла включим трек из чарта Яндекс Музыки.")
                    : tr("Если последний трек в очереди локальный, воспроизведение остановится.")}
            </p>
            {toggle(tr("Переход без паузы · предзагрузка"), 'gapless')}
            {toggle(tr("Автосведение по ритму"), 'autoDJ')}
            {toggle(tr("Адаптивные переходы"), 'adaptiveTransition')}
            <p>{tr("Плеер учитывает темп соседних записей и их длину. Треки одного альбома предзагружаются и играют без наложения.")}</p>
            <Level
              title={tr("Плавный переход")}
              min={0}
              max={8}
              step={1}
              value={s.fade}
              update={(fade) => change({ fade })}
              unit=" с"
            />
            {toggle(tr("Пропускать тишину по краям"), 'skipSilence')}
            {toggle(tr("Сокращать тихие вступления и концовки"), 'trimLong')}
            <p>{tr("Автопропуск и осциллограмма требуют анализа всей записи. Включайте их при достаточной памяти и трафике.")}</p>
            <Tools {...{ p, analysis }} />
          </>
        )}
        {tab === 'look' && (
          <>
            <label className="field">
              {tr('Язык интерфейса')}
              <select aria-label={tr('Язык интерфейса')} value={s.language === 'en' ? 'en' : 'ru'}
                onChange={(event) => change({language: event.target.value})}>
                <option value="ru">Русский</option>
                <option value="en">English</option>
              </select>
            </label>
            {toggle(tr("Снизить прозрачность"), 'solid', false)}
            {toggle(tr("Анимация серебристого фона"), 'motion')}
            {lookView}
            {toggle(tr("Яркость фона по обложке"), 'tint', true)}
            {toggle(tr("Живые обложки"), 'artMotion', true)}
            {toggle(tr("Осциллограмма вместо полосы"), 'waveform')}
            {toggle(tr("Сворачивать в трей при закрытии"), 'tray')}
            <WidgetManager records={s.homeWidgets} change={change} />
            <h3>{tr("Звуки noctlume")}</h3>
            {toggle(tr("Звуки интерфейса"), 'sounds', true)}
            {s.sounds !== false && (
              <>
                <Level
                  title={tr("Громкость звуков")}
                  value={s.soundVolume ?? 0.23}
                  update={(soundVolume) => change({ soundVolume })}
                  unit="%"
                />
                <Button onClick={() => setTimeout(() => sound('success'), 120)}>{tr("Послушать")}</Button>
              </>
            )}
          </>
        )}
        {tab === 'eco' && (
          <>
            {toggle(tr("Экономичный режим"), 'eco', true)}
            <p>{tr("В экономичном режиме фон и волна замирают через четыре секунды без действий. Свёрнутое окно не рисует анимации. Нейросети запускаются только по запросу.")}</p>
          </>
        )}
        {tab === 'connect' && (
          <>
            <Remote notice={notice} />
            <Keys {...props} />
            <PresenceSettings {...props} />
          </>
        )}
        {tab === 'data' && (
          <>
            <h3>{tr("Приложение · ")}{manifest.version}</h3>
            {cacheView}
            <ReleaseUpdates settings={s} change={change} />
            <h3>{tr("Локальные модели")}</h3>
            <p>{tr("Файлы проверяются по SHA-256 и доступны всем профилям этого пользователя Windows. Обработка выполняется на компьютере.")}</p>
            <ModelManager />
            <h3>{tr("Перенос настроек")}</h3>
            <p>{tr("Эквалайзер, интерфейс и воспроизведение. Данные входа, пути, история и привязки устройств исключены.")}</p>
            <div className="hrow actions">
              <Button
                onClick={async () => {
                  try {
                    if (
                      await call(
                        'exportPrefs',
                        JSON.stringify(preferences(s, p.baseEq, p.baseCenter), null, 2),
                      )
                    )
                      notice(tr("Настройки сохранены"))
                  } catch (e) {
                    notice(e.message)
                  }
                }}
              >{tr("Экспорт")}</Button>
              <Button
                onClick={async () => {
                  try {
                    const v = await call('importPrefs')
                    if (!v) return
                    if (v.version !== 1) throw Error('Неверная версия файла')
                    const ok = preferences(v.settings, v.eq, v.center)
                    change(ok.settings)
                    p.storeEq(ok.eq)
                    p.storeCenter(ok.center)
                    notice(tr("Настройки загружены"))
                  } catch (e) {
                    notice(e.message)
                  }
                }}
              >{tr("Импорт")}</Button>
            </div>
          </>
        )}
      </div>
    </div>
  )
}
