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
import { sound } from './events'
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
  look: 'прозрачность анимация фон обложки осциллограмма трей звуки виджеты расширения главная json',
  eco: 'экономичный режим память',
  connect: 'горячие клавиши управление телефон discord',
  data: 'модели вокал перевод кэш обновления версия приложение экспорт импорт резервные копии восстановить резервная копия бэкап',
}
export function SettingsRail({ tab, select, back }) {
  const [query, filter] = useState('')
  const visible = sections.filter(([key, title]) =>
    (title + ' ' + topic[key]).toLowerCase().includes(query.trim().toLowerCase()),
  )
  return (
    <aside className="panel prefsNav">
      <button className="prefsBack" onClick={back}>
        <ArrowLeft /> В плеер
      </button>
      <input
        type="search"
        className="filter"
        value={query}
        aria-label="Поиск настроек"
        placeholder="Поиск настроек"
        onChange={(e) => filter(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && visible.length) select(visible[0][0])
        }}
      />
      <nav aria-label="Настройки">
        {!visible.length && <p className="muted">Раздел не найден</p>}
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
            {title}
          </button>
        ))}
      </nav>
    </aside>
  )
}
function Level({ title, value, min = 0, max = 1, step = 0.01, unit = '', update }) {
  return (
    <label className="field">
      {title}
      <span className="hrow level">
        <input
          aria-label={title}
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
      notice('Не удалось включить образец')
    }
  }
  function answer(v) {
    const list = [...values, v]
    set(list)
    source.current?.stop()
    if (idx === 3) {
      p.setEq({ ...p.eq, bands: 12, gains: list.flatMap((n) => [n, n, n]) })
      step(-1)
      notice('Персональная коррекция применена')
    } else step(idx + 1)
  }
  return (
    <div className="calibrate">
      <h3>Персональная коррекция</h3>
      {idx < 0 ? (
        <>
          <p>Оцените комфортную громкость четырёх полос на одном звуке. Это настройка по предпочтениям.</p>
          <Button
            onClick={() => {
              step(0)
              set([])
            }}
          >
            Начать тест
          </Button>
        </>
      ) : (
        <>
          <p>
            {idx + 1} / 4 · {[125, 500, 2000, 8000][idx]} Гц
          </p>
          <div className="actions hrow">
            <Button onClick={listen}>Послушать</Button>
            {['Тихо', 'Комфортно', 'Громко'].map((s, i) => (
              <button key={s} onClick={() => answer(3 - i * 3)}>
                {s}
              </button>
            ))}
            <button onClick={() => step(-1)}>Отмена</button>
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
      <h3>Пульт на телефоне</h3>
      <p>
        Только для доверенной домашней сети. Управление по HTTP, без передачи музыки и аккаунта. Ссылка
        действует один час.
      </p>
      <div className="field">
        {state.current ? (
          'Пульт подключён'
        ) : ip ? (
          <select value={ip} onChange={(e) => choose(e.target.value)}>
            {state.addresses.map((a) => (
              <option key={a}>{a}</option>
            ))}
          </select>
        ) : (
          <button onClick={refresh}>Проверить сеть</button>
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
          {state.current ? 'Отключить' : 'Показать QR'}
        </Button>
      </div>
      {qr && <img className="remoteCode" alt="QR для управления плеером" src={qr} />}
    </>
  )
}
function Keys({ settings, change, notice }) {
  const [keys, set] = useState(settings.keys || defaultKeys)
  return (
    <>
      <h3>Глобальные клавиши</h3>
      <Switch
        label="Управлять из других приложений"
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
            notice('Сочетания настроены')
          } catch (e) {
            if (settings.keysOn) await call('hotkeys', settings.keys || defaultKeys).catch(() => {})
            notice(e.message)
          }
        }}
      >
        Применить клавиши
      </Button>
    </>
  )
}
export function Tools({ p, analysis }) {
  const { info, analyse, cancel, status } = analysis
  return (
    <>
      <div className="field">
        <span>{info ? (info.bpm || '—') + ' BPM · ' + note(info.key) : 'Темп и тональность'}</span>
        <Button
          disabled={!p.duration}
          onClick={() => {
            if (status) cancel()
            else void analyse()
          }}
        >
          {status ? 'Отменить' : 'Анализ трека'}
        </Button>
      </div>
      {status && <p role="status">{status}</p>}
      <div className="field">
        <span>Повтор A–B</span>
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
          <button disabled={p.loop.a == null} onClick={() => p.setLoop({})}>
            Сброс
          </button>
        </div>
      </div>
      <div className="field">
        До 24 треков от текущего
        <Button
          disabled={!p.duration || p.queue.length - p.index < 2 || !!status}
          onClick={() => analyse(true)}
        >
          Свести очередь
        </Button>
      </div>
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
  const [result, display] = useState('')
  const update = async () => {
    try {
      const v = await call('checkVersion', s.repo || '')
      display(v.update ? 'Доступна версия ' + v.latest : 'Новых версий не найдено')
    } catch (e) {
      display(e.message)
    }
  }
  const [, , Icon] = sections.find((o) => o[0] === tab)
  const profilesList = Object.keys(profiles)
  const select = (value, fn) => (
    <select aria-label="Профиль наушников" value={value || ''} onChange={(e) => fn(e.target.value)}>
      <option value="">Без коррекции</option>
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
          <small>Настройки</small>
          <h1>{sections.find((o) => o[0] === tab)[1]}</h1>
        </div>
      </div>
      <div className="panel prefBody" key={tab}>
        {tab === 'account' && (
          <>
            {accountView}
            {toggle('Приватное прослушивание', 'privateMode')}
            <p>
              В приватном режиме не сохраняются новая история, очередь и позиция. Статус Discord отключается.
              Сервис Яндекса продолжает получать запросы.
            </p>
            {toggle('Подмены и оригиналы', 'originals')}
          </>
        )}
        {tab === 'audio' && (
          <>
            <h3>Устройство Windows</h3>
            <div className="field">{p.device?.name || 'Определение устройства…'}</div>
            <label className="field">
              Коррекция наушников
              {select(p.profile ?? p.eq.profile, (v) => {
                if (p.profile !== undefined) change({ outputs: { ...s.outputs, [p.device.id]: v } })
                else patch('profile', v)
              })}
            </label>
            {p.device?.id && (
              <Switch
                label="Запомнить профиль для этого устройства"
                value={p.profile !== undefined}
                onChange={p.rememberOutput}
              />
            )}
            <p>
              Профиль запоминает коррекцию, эквалайзер, баланс вокала и громкость. На новом выходе громкость
              при переключении ограничена 25 %.
            </p>
            {toggle('Пауза при отключении или смене устройства', 'pauseDisconnect')}
            <h3>Источник</h3>
            {quality}
            <h3>WASAPI Exclusive</h3>
            <p>
              Занимает устройство до отключения. Звук проходит через эффекты плеера. Сначала убавьте
              громкость.
            </p>
            <Button disabled={integration.busy} onClick={() => integration.toggle(!integration.exclusive)}>
              {integration.busy
                ? 'Переключение…'
                : integration.exclusive
                  ? 'Вернуть обычный вывод'
                  : 'Включить WASAPI Exclusive'}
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
                label={'Отдельные эффекты и EQ · ' + p.active.title}
                value={!!p.specific}
                onChange={p.toggleEq}
              />
            )}
            <Switch label="Объёмный звук 8D" value={p.eq.orbit} onChange={(x) => patch('orbit', x)} />
            {toggle('Slowed + Reverb', 'slowed')}
            {toggle('Нормализация громкости', 'normalize')}
            {s.normalize && (
              <label className="field">
                Режим нормализации
                <select value={s.replayGain || 'adaptive'} onChange={(e) => change({ replayGain: e.target.value })}>
                  <option value="adaptive">По уровню записи</option>
                  <option value="track">ReplayGain · трек</option>
                  <option value="album">ReplayGain · альбом</option>
                </select>
              </label>
            )}
            <p>
              ReplayGain использует теги локальных файлов. Если нет тега альбома, берётся тег трека.
              Без подходящего тега плеер подстраивается по уровню записи. Усиление ограничено 6 дБ.
            </p>
            <Switch label="Компрессор динамики" value={p.eq.level} onChange={(x) => patch('level', x)} />
            <Level
              title="Усиление баса"
              min={0}
              max={12}
              step={1}
              value={p.eq.bass || 0}
              update={(n) => patch('bass', n)}
              unit=" дБ"
            />
            <Level
              title="Тональность"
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
            <div className="field">
              Полноэкранный текст<Button onClick={() => go({ kind: 'live', karaoke: true })}>Караоке</Button>
            </div>
          </>
        )}
        {tab === 'play' && (
          <>
            {toggle('Восстанавливать позицию при запуске', 'resume', true)}
            {toggle('Продолжать музыку после конца очереди', 'autoplay')}
            <label className="field">
              После локального трека
              <select
                disabled={!s.autoplay}
                value={localContinuation(s)}
                onChange={(e) => change({ localContinuation: e.target.value })}
              >
                <option value="stop">Стоп</option>
                <option value="library">Своя коллекция</option>
                <option value="catalog">Каталог</option>
              </select>
            </label>
            <p>
              {!s.autoplay
                ? 'Автопродолжение выключено для всех источников.'
                : localContinuation(s) === 'library'
                  ? 'Выберем из «Моих файлов» трек вне очереди. Сначала ищем того же исполнителя, затем тот же жанр. Если записей нет, остановимся.'
                  : localContinuation(s) === 'catalog'
                    ? 'После последнего файла включим трек из чарта Яндекс Музыки.'
                    : 'Если последний трек в очереди локальный, воспроизведение остановится.'}
            </p>
            {toggle('Переход без паузы · предзагрузка', 'gapless')}
            {toggle('Автосведение по ритму', 'autoDJ')}
            {toggle('Адаптивные переходы', 'adaptiveTransition')}
            <p>
              Плеер учитывает темп соседних записей и их длину. Треки одного альбома предзагружаются и играют
              без наложения.
            </p>
            <Level
              title="Плавный переход"
              min={0}
              max={8}
              step={1}
              value={s.fade}
              update={(fade) => change({ fade })}
              unit=" с"
            />
            {toggle('Пропускать тишину по краям', 'skipSilence')}
            {toggle('Сокращать тихие вступления и концовки', 'trimLong')}
            <p>
              Автопропуск и осциллограмма требуют анализа всей записи. Включайте их при достаточной памяти и
              трафике.
            </p>
            <Tools {...{ p, analysis }} />
          </>
        )}
        {tab === 'look' && (
          <>
            {toggle('Снизить прозрачность', 'solid', false)}
            {toggle('Анимация серебристого фона', 'motion')}
            {lookView}
            {toggle('Яркость фона по обложке', 'tint', true)}
            {toggle('Живые обложки', 'artMotion', true)}
            {toggle('Осциллограмма вместо полосы', 'waveform')}
            {toggle('Сворачивать в трей при закрытии', 'tray')}
            <WidgetManager records={s.homeWidgets} change={change} />
            <h3>Звуки noctlume</h3>
            {toggle('Звуки интерфейса', 'sounds', true)}
            {s.sounds !== false && (
              <>
                <Level
                  title="Громкость звуков"
                  value={s.soundVolume ?? 0.23}
                  update={(soundVolume) => change({ soundVolume })}
                  unit="%"
                />
                <Button onClick={() => setTimeout(() => sound('success'), 120)}>Послушать</Button>
              </>
            )}
          </>
        )}
        {tab === 'eco' && (
          <>
            {toggle('Экономичный режим', 'eco', true)}
            <p>
              В экономичном режиме фон и волна замирают через четыре секунды без действий. Свёрнутое окно не
              рисует анимации. Нейросети запускаются только по запросу.
            </p>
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
            <h3>Приложение · {manifest.version}</h3>
            {cacheView}
            <h3>Локальные модели</h3>
            <p>Файлы проверяются по SHA-256 и доступны всем профилям этого пользователя Windows. Обработка выполняется на компьютере.</p>
            <ModelManager />
            <h3>Перенос настроек</h3>
            <p>
              Эквалайзер, интерфейс и воспроизведение. Данные входа, пути, история и привязки устройств
              исключены.
            </p>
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
                      notice('Настройки сохранены')
                  } catch (e) {
                    notice(e.message)
                  }
                }}
              >
                Экспорт
              </Button>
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
                    notice('Настройки загружены')
                  } catch (e) {
                    notice(e.message)
                  }
                }}
              >
                Импорт
              </Button>
            </div>
            <h3>Обновления</h3>
            {toggle('Проверять обновления при запуске и раз в сутки', 'updates', true)}
            <p>Поиск новых версий рядом с EXE. Для онлайн-проверки укажите репозиторий с релизами GitHub.</p>
            <label className="field">
              GitHub
              <input
                className="filter"
                placeholder="автор/проект"
                value={s.repo || ''}
                onChange={(e) => change({ repo: e.target.value })}
              />
            </label>
            <Button onClick={update}>Проверить обновления</Button>
            <p role="status">{result}</p>
            <Button onClick={() => call('open', 'releases').catch((e) => notice(e.message))}>
              Скачать noctlume с GitHub
            </Button>
          </>
        )}
      </div>
    </div>
  )
}
