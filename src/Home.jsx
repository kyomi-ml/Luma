import { Choice } from './Choice'
import { tr, uiLocale } from './uiText.mjs'
import { useMemo, useState, useRef, useLayoutEffect } from 'react'
import {
  ArrowDown,
  ArrowUp,
  ChevronLeft,
  ChevronRight,
  AudioLines,
  Compass,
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
  X,
} from 'lucide-react'
import { Button, IconButton as Icon } from './panels'
import { Wave } from './graphics'
import { HomeWidgets } from './Widgets'
import { readWidgets } from './widgetSdk.mjs'
import { GlassLayer } from './components/liquid-glass/glass-layer'
import { engine, unique } from './player'
import { SenseStrip, ReplayStrip } from './HomeListening'
import { HomeStart, LayoutTransfer } from './HomeStart'
import { defaultLayout, names, pages } from './homeLayout.mjs'
import { Discover } from './Discover'
import { discoverText as text } from './discoveryText.mjs'
export { defaultLayout, layoutOf } from './homeLayout.mjs'

function releaseDate(album) {
  if (album.releaseDate) {
    const date = new Date(album.releaseDate)
    if (Number.isFinite(date.getTime())) return date.toLocaleDateString(uiLocale(), { timeZone: 'UTC' })
  }
  if (album.year) return album.year
  if (Number.isFinite(album.foundAt)) return text('found') + ' · ' + new Date(album.foundAt).toLocaleDateString(uiLocale())
  return ''
}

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
      <label className="field">{tr("При запуске")}{' '}
        <Choice
          autoFocus
          aria-label={tr("Стартовый раздел")}
          value={value.start}
          onChange={(e) => change({ ...value, start: e.target.value })}
        >
          {Object.entries(pages).map(([id, label]) => (
            <option key={id} value={id}>
              {tr(label)}
            </option>
          ))}
        </Choice>
      </label>
      <LayoutTransfer value={value} change={change} />
      <p className="muted">{tr("Перетащите блок или используйте стрелки.")}</p>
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
          <span className="grow">{tr(names[id])}</span>
          <Icon icon={ArrowUp} title={tr("Выше · ") + tr(names[id])} disabled={!i} onClick={() => move(id, i - 1)} />
          <Icon
            icon={ArrowDown}
            title={tr("Ниже · ") + tr(names[id])}
            disabled={i === value.order.length - 1}
            onClick={() => move(id, i + 1)}
          />
          <Icon
            icon={value.hidden.includes(id) ? EyeOff : Eye}
            title={(value.hidden.includes(id) ? tr('Показать') : tr('Скрыть')) + ' · ' + tr(names[id])}
            onClick={() => toggle(id)}
          />
        </div>
      ))}
      <div className="hrow stickyActions">
        <Icon title={tr("Сбросить раскладку")} icon={RotateCcw} onClick={() => change(defaultLayout)} />
        <div className="grow" />
        <Button onClick={cancel}>{tr("Отмена")}</Button>
        <Button primary onClick={save}>{tr("Готово")}</Button>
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
            <button className="link" onClick={more}>{tr("Все ")}<ChevronRight />
            </button>
          )}
          {items.length > columns && (
            <>
              <Icon
                title={tr("Назад · ") + title}
                icon={ChevronLeft}
                disabled={!index}
                onClick={() => setOffset(Math.max(0, index - columns))}
              />
              <Icon
                title={tr("Дальше · ") + title}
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
            <small>{t.artist || (t.tracks ? tr('Треков · ') + t.tracks.length : '')}</small>
          </button>
        ))}
      </div>
    </section>
  )
}

export function Home({
  localIndex,
  source,
  change,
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
  preview = false,
  canPreview,
  liked,
  like,
  openArtist,
  notice,
}) {
  const [discovery, setDiscovery] = useState(false)
  const trigger = useRef()
  const closeDiscovery = () => {
    setDiscovery(false)
    requestAnimationFrame(() => trigger.current?.focus({ preventScroll: true }))
  }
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
      <h1>{tr("Главная")}</h1>
      <div className="hrow">
        {!introductory && !account && !files.length && !recent.length && (
          <button className="plainLink" title={tr("Добавить файлы")} onClick={importFiles}>
            <FolderPlus />{tr("Добавить файлы")}</button>
        )}
        <button ref={customizeButton} className="customButton" aria-label={tr("Настроить главную")} onClick={customize}>
          <SlidersHorizontal />
          {editing ? tr("Готово") : tr("Настроить")}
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
            <small>{tr("Продолжить")}</small>
            <strong>
              {p.active.title} · {p.active.artist}
            </strong>
          </div>
        </button>
        <Icon
          title={p.playing ? tr("Приостановить") : tr("Продолжить воспроизведение")}
          icon={p.playing ? Pause : Play}
          filled
          onClick={p.toggle}
        />
      </div>
    ),
    wave: discovery ? (
      <Discover
        key={String(account?.uid) + String(settings.privateMode)}
        {...{ p, account, chart, files, canPreview, liked, like, openArtist, show, change, settings, notice, Cover }}
        close={closeDiscovery}
      />
    ) : (
      <section className="hero nocturne">
        <div className="stardust" />
        <div className="eclipse" />
        {!preview && <Wave playing={p.playing} motion={movement} engine={engine} eco={settings.eco === true} />}
        <div className="heroText">
          <div className="eyebrow">
            <AudioLines />
            {account ? tr("Для вас · Яндекс Музыка") : tr("По мотивам чарта")}
          </div>
          <h2>{tr("Моя волна")}</h2>
          {p.wave && p.active && (
            <div className="waveNow">
              <Cover item={p.active} />
              <small>{text(p.loading ? 'searching' : p.playing ? 'playing' : 'paused')} · {p.active.title} · {p.active.artist}</small>
            </div>
          )}
          <div className="hrow">
            <Button primary icon={p.wave && p.playing ? Pause : Play} onClick={() => startWave()}>
              {p.wave && p.playing ? tr("Пауза") : p.wave ? tr("Продолжить") : tr("Слушать")}
            </Button>
            <button
              data-glass-host=""
              className="orb"
              title={tr("Настроить подборку")}
              aria-label={tr("Настроить подборку")}
              onClick={() => show({ kind: 'mix' })}
            >
              <GlassLayer material="clear" tint={0.35} blur={3} backdrop=".hero" />
              <SlidersVertical />
            </button>
          </div>
        </div>
        <button data-glass-host="" ref={trigger} className="timedMix discoverLaunch" title={text('open')}
          onClick={() => canPreview ? setDiscovery(true) : notice(text('blocked'))}>
          <GlassLayer material="clear" tint={0.35} blur={3} backdrop=".hero" />
          <Compass /><span>{text('open')}</span>
        </button>
        <button data-glass-host="" className="timedMix" title={tr("Микс на время")} onClick={openMix}>
          <GlassLayer material="clear" tint={0.35} blur={3} backdrop=".hero" />
          <Timer />{tr("Микс на время")}</button>
      </section>
    ),
    sense: (files.length > 0 || (!settings.privateMode && settings.senseLast?.length > 0)) && (
      <SenseStrip {...{ settings, show, change, p, localIndex, source, Cover }} />
    ),
    replay: p.journal.length > 0 && !settings.privateMode && (
      <ReplayStrip journal={p.journal} playing={p.playing} show={show} settings={settings} change={change} />
    ),
    recent: recent.length > 0 && (
      <Shelf
        title={tr(names.recent)}
        items={recent}
        Cover={Cover}
        choose={(_, i) => p.play(recent, i)}
        more={() => go('history')}
      />
    ),
    repeat: repeat.length > 0 && (
      <Shelf title={tr(names.repeat)} items={repeat} Cover={Cover} choose={(_, i) => p.play(repeat, i)} />
    ),
    lists: lists.length > 0 && (
      <Shelf title={tr(names.lists)} items={lists} Cover={Cover} choose={go} more={() => go('lists')} />
    ),
    albums: albums.length > 0 && <Shelf title={tr(names.albums)} items={albums} Cover={Cover} choose={go} />,
    files: files.length > 0 && (
      <Shelf
        title={tr(names.files)}
        items={files}
        Cover={Cover}
        choose={(_, i) => p.play(files, i)}
        more={() => go('files')}
      />
    ),
    releases: Object.keys(experience.follow).length > 0 && (
      <section className="releaseFeed panel">
        <div className="section">
          <h2>{tr("Новые релизы")}</h2>
          <button onClick={() => experience.checkArtists()}>{tr("Проверить")}</button>
        </div>
        {experience.alerts.map((a) => (
          <div className="releaseEntry" key={a.id}>
            <button onClick={() => go(a)} className="hrow grow">
              <Cover item={a} />
              <div className="names grow"><strong>{a.title}</strong><small>{a.artist}</small></div>
              <small>{releaseDate(a)}</small>
            </button>
            <Icon icon={X} title={text('hide') + ' · ' + a.title}
              onClick={() => experience.setAlerts(rows => rows.filter(row => row.id !== a.id))} />
          </div>
        ))}
        {!!experience.alerts.length && <button onClick={() => experience.setAlerts([])}>{tr("Прочитано")}</button>}
      </section>
    ),
    chart: (
      <section>
        <div className="section">
          <h2>{tr("Чарт Яндекс Музыки")}</h2>
          {!!chart.length && (
            <button className="link" onClick={() => go('chart')}>{tr("Все треки ")}<ChevronRight />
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
            {chartError ? <button onClick={reload}>{tr("Загрузить чарт ещё раз")}</button> : tr("Загружаю чарт…")}
          </div>
        )}
      </section>
    ),
  }
  const active = layout.order.filter((k) => !layout.hidden.includes(k) && blocks[k] &&
    (!preview || !['replay', 'sense', 'releases'].includes(k)))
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
      {!preview && !!widgets.length && <HomeWidgets rows={widgets} go={go} />}
      {(preview ? active.slice(0, 3) : active).map((k) => (
        <div key={k} className={'block block-' + k}>
          {blocks[k]}
        </div>
      ))}
      {!active.length && !widgets.length && (
        <div className="empty">
          <Radio />{tr("Нет доступных блоков")}<Button onClick={customize}>{tr("Выбрать блоки")}</Button>
        </div>
      )}
      {welcome === 'existing' && !account && !files.length && (
        <div className="welcomeFoot">
          <UserRound />
          <div className="grow">
            <strong>{tr("Своя музыка в noctlume")}</strong>
            <p>{tr("Локальные файлы доступны без входа. Для облака noctlume потребуется приглашение.")}</p>
          </div>
          <Button onClick={login}>{tr("Войти через Яндекс")}</Button>
        </div>
      )}
    </div>
  )
}
