import { tr } from './uiText.mjs'
import { useEffect, useState, useRef, useMemo } from 'react'
import {
  ArrowDown,
  ArrowUp,
  X,
  Undo2,
  ListMusic,
  ListStart,
  Hand,
  Copy,
  AudioLines,
  SlidersHorizontal,
  Maximize2,
} from 'lucide-react'
import { IconButton as Icon, Button, Lyrics, Switch } from './panels'
import { clock } from './player'
import { TimelineButton } from './LyricView'
import { continuationSource, reasons } from './queuePlan.mjs'
import { queueText as say } from './queueText.mjs'
import { TransportStatus } from './TransportStatus'
import { MixProgress } from './mix.jsx'

function Queue({ p, resolve, Cover, settings, change, configure }) {
  const drag = useRef(null)
  const source = continuationSource(p.shuffle ? p.active : resolve(p.queue.at(-1)), settings, p.wave)
  const hasAuto = useMemo(() => p.queue.some((t) => t.suggestion && !t.queuedByHand), [p.queue])
  const first = Math.max(0, p.index - 1)
  const [limit, setLimit] = useState(60)
  const playing = useRef()
  useEffect(() => {
    playing.current?.scrollIntoView({ block: 'nearest' })
  }, [p.index])
  function dragEnd() {
    drag.current?.target?.removeAttribute('data-insert')
    drag.current = null
  }
  return (
    <>
      <div className="section queueTools">
        <small>{p.queue.length ? p.index + 1 + tr(" из ") + p.queue.length : tr("Пока пусто")}</small>
        {p.canUndoQueue && (
          <button className="link" onClick={p.undoQueue}><Undo2 />{tr("Вернуть")}</button>
        )}
      </div>
      {p.hasRadioBatch && <button className="link" onClick={p.returnFromRadio}>{say('return')}</button>}
      {p.transportStatus && <TransportStatus p={p} />}
      {p.lastFailure && p.lastFailure.occurrence !== p.queueEntries[p.index] && (
        <button className="link" onClick={p.retryTrack}>{say('retryLast')}</button>
      )}
      <details className="queueActions">
        <summary>{say('options')}</summary>
        {p.queue.length > 1 && <>
          <button className="link" onClick={p.clearUpcoming}>{say('clear')}</button>
          {hasAuto && <button className="link" onClick={p.clearSuggestions}>{say('clearAuto')}</button>}
          <button className="link" onClick={p.keepCurrent}>{tr('Оставить текущий')}</button>
        </>}
        <Switch label={say('skip')} value={!!settings.skipUnavailable}
          onChange={(skipUnavailable) => change({ skipUnavailable })} />
      </details>
      {p.goal && <MixProgress p={p} settings={settings} />}
      {p.queue.length === 0 && (
        <div className="quietState">
          <ListMusic />{tr("Выберите музыку, чтобы начать слушать.")}</div>
      )}
      {first > 0 && limit <= first && (
        <button className="link" onClick={() => setLimit(first + 60)}>{tr("Показать предыдущие")}</button>
      )}
      {p.queue.slice(Math.max(0, first - limit), p.index + limit).map((raw, n) => {
        const i = n + Math.max(0, first - limit),
          t = resolve(raw),
          current = i === p.index,
          reason = Object.hasOwn(reasons, raw.suggestion) ? reasons[raw.suggestion] : null
        return (
          <div key={p.queueEntries[i]}>
            {current && <h3>{tr("Сейчас играет")}</h3>}
            {i === p.index + 1 && <h3>{tr("Далее")}</h3>}
            <div className={'qRow ' + (current ? 'selected' : '')} ref={current ? playing : null}
              onDragOver={(e) => {
                if (drag.current?.queue !== p.queue) return
                e.preventDefault()
                const item = drag.current
                if (item.target !== e.currentTarget) item.target?.removeAttribute('data-insert')
                item.target = e.currentTarget
                if (i !== item.index) item.target.dataset.insert = i > item.index ? 'below' : 'above'
              }}
              onDrop={(e) => {
                if (drag.current?.queue !== p.queue) return
                e.preventDefault()
                p.editQueue(drag.current.index, i)
                dragEnd()
              }}
            >
              <button
                draggable
                onDragStart={(e) => {
                  drag.current = { queue: p.queue, index: i }
                  e.dataTransfer.effectAllowed = 'move'
                  e.dataTransfer.setData('text/plain', 'noctlume')
                }}
                onDragEnd={dragEnd}
                onClick={() => (current ? p.toggle() : p.play(p.queue, i, p.wave))}
                className="hrow grow"
                title={t.title}
              >
                <Cover item={t} />
                <div className="names grow">
                  <strong>{t.title}</strong>
                  <small>
                    {t.artist}
                    {raw.queuedByHand && <Hand className="queueMark" size={12} role="img" aria-label={say('manual')} />}
                    {p.shuffle && i === p.nextSlot && !current && <ListStart className="queueMark" size={12} role="img" aria-label={say('next')} />}
                  </small>
                </div>
              </button>
              {i > p.index + 1 && (
                <Icon title={tr("Играть следующим")} icon={ListStart} onClick={() => p.editQueue(i, p.index + 1)} />
              )}
              <Icon title={tr("Выше")} icon={ArrowUp} disabled={!i} onClick={() => p.editQueue(i, i - 1)} />
              <Icon
                title={tr("Ниже")}
                icon={ArrowDown}
                disabled={i === p.queue.length - 1}
                onClick={() => p.editQueue(i, i + 1)}
              />
              <Icon
                title={reason ? tr("Убрать предложение") : tr("Убрать из очереди")}
                icon={X}
                disabled={current}
                onClick={() => p.editQueue(i, null)}
              />
            </div>
            {reason && i >= p.index && <small className="queueReason">{reason}</small>}
          </div>
        )
      })}
      {p.index + limit < p.queue.length && (
        <button className="link" onClick={() => setLimit(limit + 60)}>{tr("Показать ещё")}</button>
      )}
      {p.suggestion && (
        <section>
          <h3>{tr("Предложение")}</h3>
          <div className="qRow">
            <button className="hrow grow" title={tr("Воспроизвести предложение")} onClick={() => p.step()}>
              <Cover item={p.suggestion} />
              <div className="names grow">
                <strong>{p.suggestion.title}</strong>
                <small>{p.suggestion.artist}</small>
              </div>
            </button>
            <Icon title={tr("Играть следующим")} icon={ListStart} onClick={() => p.enqueue(p.suggestion, true)} />
            <Icon title={tr("Убрать предложение")} icon={X} onClick={p.dismissSuggestion} />
          </div>
          <small className="queueReason">{reasons[p.suggestion.suggestion]}</small>
        </section>
      )}
      <Switch
        label={tr("Автопродолжение")}
        value={settings.autoplay}
        onChange={(autoplay) => change({ autoplay })}
      />
      {p.finite ? (
        <p className="muted">{tr("Микс завершится без автопродолжения.")}</p>
      ) : settings.autoplay && p.queue.length > 0 && (
        <p className="muted">
          {source === 'stop'
            ? tr("После последнего файла плеер остановится.")
            : source === 'library'
              ? tr("Дальше — только записи из «Моих файлов», которых нет в очереди.")
              : source === 'catalog'
                ? tr("Дальше — чарт Яндекс Музыки.")
                : tr("Дальше — рекомендации Яндекс Музыки или чарт.")}{' '}
          <button className="link" onClick={() => configure('play')}>{tr("Настроить")}</button>
        </p>
      )}
    </>
  )
}

export function Inspector({
  view,
  close,
  p,
  resolve,
  Cover,
  settings,
  change,
  experience,
  configure,
  show,
  custom,
  focus,
}) {
  const now = p.selected
  return (
    <section className="inspector" aria-label={tr("Боковая панель")}>
      <div className="section inspectorHead">
        <h2>
          {tr({ queue: 'Очередь', lyrics: 'Текст песни', info: 'О треке', home: 'Настроить главную' }[view])}
        </h2>
        <Icon title={tr("Закрыть панель")} icon={X} onClick={close} />
      </div>
      <div key={view} className="inspectorScroll">
        {view === 'home' ? (
          custom
        ) : view === 'queue' ? (
          <Queue {...{ p, resolve, Cover, settings, change, configure }} />
        ) : !now ? (
          <p>{tr("Выберите трек.")}</p>
        ) : view === 'lyrics' ? (
          <>
            <div className="hrow">
              <button className="link" onClick={experience.toggleOverlay}>
                {experience.overlay ? tr("Убрать текст") : tr("Текст поверх окон")}
              </button>
            </div>
            <Lyrics track={now} elapsed={p.elapsed} seek={p.seek} />
          </>
        ) : (
          <div className="trackInfo">
            <button onClick={focus} title={tr("Открыть трек")}>
              <Cover item={now} size={400} />
            </button>
            <h2>{now.title}</h2>
            <p>{now.artist}</p>
            <label>{tr("Источник ")}<strong>{p.tag || tr(now.file ? 'На устройстве' : 'Яндекс Музыка')}</strong>
            </label>
            <label>{tr("Версия ")}<strong>{now.changed ? tr("Подмена") : tr("Основная")}</strong>
            </label>
            <label>{tr("Длительность ")}<strong>{clock(now.seconds || p.duration)}</strong>
            </label>
            <label>{tr("Выход ")}<strong>{p.device?.name || tr("Системный")}</strong>
            </label>
            <TimelineButton key={now.id} />
            <Button icon={AudioLines} onClick={() => show({ kind: 'listen' })}>{tr("Инструменты трека")}</Button>
            {p.active && <Button icon={Copy} onClick={p.copyMoment}>{say('copy')}</Button>}
            <Button icon={SlidersHorizontal} onClick={() => configure('audio')}>{tr("Качество звука")}</Button>
            <Button icon={Maximize2} onClick={focus}>{tr("Открыть трек")}</Button>
          </div>
        )}
      </div>
    </section>
  )
}
