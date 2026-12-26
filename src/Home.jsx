import { useMemo, useState, useRef, useLayoutEffect } from 'react'
import {
  ArrowDown,
  ArrowUp,
  ChevronLeft,
  ChevronRight,
  AudioLines,
  Eye,
  EyeOff,
  GripVertical,
  Pause,
  Play,
  SlidersHorizontal,
  SlidersVertical,
  Timer,
  RotateCcw,
  UserRound,
  FolderPlus,
  Radio,
} from 'lucide-react'
import { Button, IconButton as Icon } from './panels'
import { Wave } from './graphics'
import { HomeWidgets } from './Widgets'
import { readWidgets } from './widgetSdk.mjs'
import { GlassLayer } from './components/liquid-glass/glass-layer'
import { engine, unique } from './player'
import { SenseStrip } from './Sense.jsx'
import { HomeStart, LayoutTransfer } from './HomeStart'
import { defaultLayout, names, pages } from './homeLayout.mjs'
export { defaultLayout, layoutOf } from './homeLayout.mjs'

export function Customize({ value, change, save, cancel }) {
  const move = (id, to) => {
    const order = [...value.order]
    if (!order.includes(id) || to < 0 || to >= order.length) return
    order.splice(order.indexOf(id), 1)
    order.splice(to, 0, id)
    change({ ...value, order })
  }
  const toggle = (id) =>
    change({
      ...value,
      hidden: value.hidden.includes(id) ? value.hidden.filter((k) => k !== id) : [...value.hidden, id],
    })
  return (
    <div className="customize">
      <label className="field">
        При запуске{' '}
        <select
          autoFocus
          aria-label="Стартовый раздел"
          value={value.start}
          onChange={(e) => change({ ...value, start: e.target.value })}
        >
          {Object.entries(pages).map(([id, label]) => (
            <option key={id} value={id}>
              {label}
            </option>
          ))}
        </select>
      </label>
      <LayoutTransfer value={value} change={change} />
      <p className="muted">Перетащите блок или используйте стрелки.</p>
      {value.order.map((id, i) => (
        <div
          className="layoutItem"
          key={id}
          data-hidden={value.hidden.includes(id)}
          draggable
          onDragStart={(e) => e.dataTransfer.setData('text/plain', id)}
          onDragOver={(e) => e.preventDefault()}
          onDrop={(e) => {
            e.preventDefault()
            move(e.dataTransfer.getData('text/plain'), i)
          }}
        >
          <GripVertical size={15} />
          <span className="grow">{names[id]}</span>
          <Icon icon={ArrowUp} title={'Выше · ' + names[id]} disabled={!i} onClick={() => move(id, i - 1)} />
          <Icon
            icon={ArrowDown}
            title={'Ниже · ' + names[id]}
            disabled={i === value.order.length - 1}
            onClick={() => move(id, i + 1)}
          />
          <Icon
            icon={value.hidden.includes(id) ? EyeOff : Eye}
            title={(value.hidden.includes(id) ? 'Показать' : 'Скрыть') + ' · ' + names[id]}
            onClick={() => toggle(id)}
          />
        </div>
      ))}
      <div className="hrow stickyActions">
        <Icon title="Сбросить раскладку" icon={RotateCcw} onClick={() => change(defaultLayout)} />
        <div className="grow" />
        <Button onClick={cancel}>Отмена</Button>
        <Button primary onClick={save}>
          Готово
        </Button>
      </div>
    </div>
  )
}

function Shelf({ title, items, Cover, choose, more }) {
  const [offset, setOffset] = useState(0)
  const [columns, setColumns] = useState(6)
  const grid = useRef()
  useLayoutEffect(() => {
    const resize = new ResizeObserver(() =>
      setColumns(getComputedStyle(grid.current).gridTemplateColumns.split(' ').length),
    )
    resize.observe(grid.current)
    return () => resize.disconnect()
  }, [])
  const index = Math.min(offset, Math.max(0, items.length - columns))
  return (
    <section className="shelf">
      <div className="section">
        <h2>{title}</h2>
        <div className="hrow">
          {more && (
            <button className="link" onClick={more}>
              Все <ChevronRight />
            </button>
          )}
          {items.length > columns && (
            <>
              <Icon
                title={'Назад · ' + title}
                icon={ChevronLeft}
                disabled={!index}
                onClick={() => setOffset(Math.max(0, index - columns))}
              />
              <Icon
                title={'Дальше · ' + title}
                icon={ChevronRight}
                disabled={index + columns >= items.length}
                onClick={() => setOffset(index + columns)}
              />
            </>
          )}
        </div>
      </div>
      <div className="shelfGrid" ref={grid}>
        {items.slice(index, index + 6).map((t, i) => (
          <button key={i + '-' + t.id} onClick={() => choose(t, index + i)} title={t.title}>
            <Cover item={t} size={400} />
            <strong>{t.title}</strong>
            <small>{t.artist || (t.tracks ? 'Треков · ' + t.tracks.length : '')}</small>
          </button>
        ))}
      </div>
    </section>
  )
}

export function Home({
  layout,
  customize,
  editing,
  welcome,
  chooseStart,
  p,
  account,
  files,
  lists,
  albums,
  chart,
  chartError,
  reload,
  go,
  importFiles,
  login,
  experience,
  show,
  openMix,
  startWave,
  movement,
  settings,
  Cover,
  TrackRows,
  focus,
}) {
  const recent = useMemo(() => unique(p.history.filter((t) => !t.failed)).slice(0, 24), [p.history])
  const repeat = useMemo(() => {
    const counts = new Map()
    for (const t of p.history) if (!t.failed) counts.set(t.id, 1 + (counts.get(t.id) || 0))
    return recent.filter((t) => counts.get(t.id) > 1).sort((a, b) => counts.get(b.id) - counts.get(a.id))
  }, [recent, p.history])
  const customizeButton = useRef(null)
  const widgets = useMemo(
    () => readWidgets(settings.homeWidgets).filter((row) => row.enabled),
    [settings.homeWidgets],
  )
  const wasEditing = useRef(false)
  useLayoutEffect(() => {
    if (wasEditing.current && !editing && document.activeElement === document.body)
      customizeButton.current?.focus({ preventScroll: true })
    wasEditing.current = editing
  }, [editing])
  const introductory =
    welcome === 'offer' && !editing && !account && !files.length && !lists.length && !recent.length
  const heading = (
    <header className="homeHead section">
      <h1>Главная</h1>
      <div className="hrow">
        {!introductory && !account && !files.length && !recent.length && (
          <button className="plainLink" title="Добавить файлы" onClick={importFiles}>
            <FolderPlus />
            Добавить файлы
          </button>
        )}
        <button ref={customizeButton} className="customButton" aria-label="Настроить главную" onClick={customize}>
          <SlidersHorizontal />
          {editing ? 'Готово' : 'Настроить'}
        </button>
      </div>
    </header>
  )
  const blocks = {
    resume: p.active && !settings.privateMode && (
      <div className="returnRow">
        <button className="hrow" onClick={focus}>
          <Cover item={p.active} />
          <div className="names">
            <small>Продолжить</small>
            <strong>
              {p.active.title} · {p.active.artist}
            </strong>
          </div>
        </button>
        <Icon
          title={p.playing ? 'Приостановить' : 'Продолжить воспроизведение'}
          icon={p.playing ? Pause : Play}
          filled
          onClick={p.toggle}
        />
      </div>
    ),
    wave: (
      <section className="hero nocturne">
        <div className="stardust" />
        <div className="eclipse" />
        <Wave playing={p.playing} motion={movement} engine={engine} eco={settings.eco !== false} />
        <div className="heroText">
          <div className="eyebrow">
            <AudioLines />
            {account ? 'Для вас · Яндекс Музыка' : 'По мотивам чарта'}
          </div>
          <h2>Моя волна</h2>
          <div className="hrow">
            <Button primary icon={p.wave && p.playing ? Pause : Play} onClick={() => startWave()}>
              {p.wave && p.playing ? 'Пауза' : p.wave ? 'Продолжить' : 'Слушать'}
            </Button>
            <button
              data-glass-host=""
              className="orb"
              title="Настроить подборку"
              aria-label="Настроить подборку"
              onClick={() => show({ kind: 'mix' })}
            >
              <GlassLayer material="clear" tint={0.35} blur={3} backdrop=".hero" />
              <SlidersVertical />
            </button>
          </div>
        </div>
        <button data-glass-host="" className="timedMix" title="Микс на время" onClick={openMix}>
          <GlassLayer material="clear" tint={0.35} blur={3} backdrop=".hero" />
          <Timer />
          Микс на время
        </button>
      </section>
    ),
    sense: files.length > 0 && <SenseStrip settings={settings} show={show} />,
    replay: p.journal.length > 0 && !settings.privateMode && (
      <section className="panel replayEntry">
        <div className="grow">
          <h2>Replay</h2>
          <small>Музыкальные итоги за день, неделю, месяц или год</small>
        </div>
        <Button onClick={() => show({ kind: 'replay' })}>Открыть Replay</Button>
      </section>
    ),
    recent: recent.length > 0 && (
      <Shelf
        title={names.recent}
        items={recent}
        Cover={Cover}
        choose={(_, i) => p.play(recent, i)}
        more={() => go('history')}
      />
    ),
    repeat: repeat.length > 0 && (
      <Shelf title={names.repeat} items={repeat} Cover={Cover} choose={(_, i) => p.play(repeat, i)} />
    ),
    lists: lists.length > 0 && (
      <Shelf title={names.lists} items={lists} Cover={Cover} choose={go} more={() => go('lists')} />
    ),
    albums: albums.length > 0 && <Shelf title={names.albums} items={albums} Cover={Cover} choose={go} />,
    files: files.length > 0 && (
      <Shelf
        title={names.files}
        items={files}
        Cover={Cover}
        choose={(_, i) => p.play(files, i)}
        more={() => go('files')}
      />
    ),
    releases: Object.keys(experience.follow).length > 0 && (
      <section className="releaseFeed panel">
        <div className="section">
          <h2>Новые релизы</h2>
          <button onClick={() => experience.checkArtists()}>Проверить</button>
        </div>
        {experience.alerts.map((a) => (
          <button key={a.id} onClick={() => go(a)}>
            {a.artist} · {a.title}
          </button>
        ))}
        {!!experience.alerts.length && <button onClick={() => experience.setAlerts([])}>Прочитано</button>}
      </section>
    ),
    chart: (
      <section>
        <div className="section">
          <h2>Чарт Яндекс Музыки</h2>
          {!!chart.length && (
            <button className="link" onClick={() => go('chart')}>
              Все треки <ChevronRight />
            </button>
          )}
        </div>
        {chart.length ? (
          <div className="two">
            {TrackRows({ items: chart.slice(0, 4), context: chart, numbered: true })}
            <div className="rightTracks">
              {TrackRows({ items: chart.slice(4, 8), context: chart, numbered: true, offset: 4 })}
            </div>
          </div>
        ) : (
          <div className="empty">
            {chartError ? <button onClick={reload}>Загрузить чарт ещё раз</button> : 'Загружаю чарт…'}
          </div>
        )}
      </section>
    ),
  }
  const active = layout.order.filter((k) => !layout.hidden.includes(k) && blocks[k])
  return (
    <div className="homeView">
      {heading}
      {introductory && (
        <HomeStart
          movement={movement}
          choose={(source) => {
            if (!source) customizeButton.current?.focus({ preventScroll: true })
            chooseStart(source)
          }}
        />
      )}
      {!!widgets.length && <HomeWidgets rows={widgets} go={go} />}
      {active.map((k) => (
        <div key={k} className={'block block-' + k}>
          {blocks[k]}
        </div>
      ))}
      {!active.length && !widgets.length && (
        <div className="empty">
          <Radio />
          Нет доступных блоков<Button onClick={customize}>Выбрать блоки</Button>
        </div>
      )}
      {welcome === 'existing' && !account && !files.length && (
        <div className="welcomeFoot">
          <UserRound />
          <div className="grow">
            <strong>Своя музыка в noctlume</strong>
            <p>Локальные файлы доступны без входа. Для облака noctlume потребуется приглашение.</p>
          </div>
          <Button onClick={login}>Войти через Яндекс</Button>
        </div>
      )}
    </div>
  )
}
