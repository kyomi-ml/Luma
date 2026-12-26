import { useEffect, useState, useRef, useMemo } from 'react'
import {
  ArrowDown,
  ArrowUp,
  X,
  Undo2,
  ListMusic,
  ListStart,
  AudioLines,
  SlidersHorizontal,
  Maximize2,
} from 'lucide-react'
import { IconButton as Icon, Button, Lyrics, Switch } from './panels'
import { clock } from './player'
import { continuationSource, reasons } from './queuePlan.mjs'
import { MixProgress } from './mix.jsx'

function Queue({ p, resolve, Cover, settings, change, configure }) {
  const [undo, setUndo] = useState(null)
  const source = continuationSource(resolve(p.queue.at(-1)), settings, p.wave)
  const canUndo = useMemo(
    () =>
      undo &&
      undo.shortened.length === p.queue.length &&
      undo.original[undo.index] === p.activeRaw &&
      undo.shortened.every((v, i) => v === p.queue[i]),
    [undo, p.queue, p.activeRaw],
  )
  const first = Math.max(0, p.index - 1)
  const [limit, setLimit] = useState(60)
  const playing = useRef()
  useEffect(() => {
    playing.current?.scrollIntoView({ block: 'nearest' })
  }, [p.index])
  const remove = (i) => {
    const shortened = p.queue.filter((_, idx) => idx !== i)
    setUndo({ original: p.queue, index: p.index, shortened })
    p.editQueue(i, null)
  }
  return (
    <>
      <div className="section queueTools">
        <small>{p.queue.length ? p.index + 1 + ' из ' + p.queue.length : 'Пока пусто'}</small>
        {canUndo && (
          <button
            className="link"
            onClick={() => {
              p.restoreQueue(undo.original, undo.index)
              setUndo(null)
            }}
          >
            <Undo2 />
            Вернуть
          </button>
        )}
        {p.queue.length > 1 && (
          <button
            className="link"
            onClick={() => {
              p.keepCurrent()
              setUndo(null)
            }}
          >
            Оставить текущий
          </button>
        )}
      </div>
      {p.goal && <MixProgress p={p} settings={settings} />}
      {p.queue.length === 0 && (
        <div className="quietState">
          <ListMusic />
          Выберите музыку, чтобы начать слушать.
        </div>
      )}
      {first > 0 && limit <= first && (
        <button className="link" onClick={() => setLimit(first + 60)}>
          Показать предыдущие
        </button>
      )}
      {p.queue.slice(Math.max(0, first - limit), p.index + limit).map((raw, n) => {
        const i = n + Math.max(0, first - limit),
          t = resolve(raw),
          current = i === p.index,
          reason = Object.hasOwn(reasons, raw.suggestion) ? reasons[raw.suggestion] : null
        return (
          <div key={i + '-' + raw.id}>
            {current && <h3>Сейчас играет</h3>}
            {i === p.index + 1 && <h3>Далее</h3>}
            <div className={'qRow ' + (current ? 'selected' : '')} ref={current ? playing : null}>
              <button
                onClick={() => (current ? p.toggle() : p.play(p.queue, i, p.wave))}
                className="hrow grow"
                title={t.title}
              >
                <Cover item={t} />
                <div className="names grow">
                  <strong>{t.title}</strong>
                  <small>{t.artist}</small>
                </div>
              </button>
              {i > p.index + 1 && (
                <Icon title="Играть следующим" icon={ListStart} onClick={() => p.editQueue(i, p.index + 1)} />
              )}
              <Icon title="Выше" icon={ArrowUp} disabled={!i} onClick={() => p.editQueue(i, i - 1)} />
              <Icon
                title="Ниже"
                icon={ArrowDown}
                disabled={i === p.queue.length - 1}
                onClick={() => p.editQueue(i, i + 1)}
              />
              <Icon
                title={reason ? 'Убрать предложение' : 'Убрать из очереди'}
                icon={X}
                disabled={current}
                onClick={() => remove(i)}
              />
            </div>
            {reason && i >= p.index && <small className="queueReason">{reason}</small>}
          </div>
        )
      })}
      {p.index + limit < p.queue.length && (
        <button className="link" onClick={() => setLimit(limit + 60)}>
          Показать ещё
        </button>
      )}
      {p.suggestion && (
        <section>
          <h3>Предложение</h3>
          <div className="qRow">
            <button className="hrow grow" title="Воспроизвести предложение" onClick={() => p.step()}>
              <Cover item={p.suggestion} />
              <div className="names grow">
                <strong>{p.suggestion.title}</strong>
                <small>{p.suggestion.artist}</small>
              </div>
            </button>
            <Icon title="Играть следующим" icon={ListStart} onClick={() => p.enqueue(p.suggestion, true)} />
            <Icon title="Убрать предложение" icon={X} onClick={p.dismissSuggestion} />
          </div>
          <small className="queueReason">{reasons[p.suggestion.suggestion]}</small>
        </section>
      )}
      <Switch
        label="Автопродолжение"
        value={settings.autoplay}
        onChange={(autoplay) => change({ autoplay })}
      />
      {p.finite ? (
        <p className="muted">Микс завершится без автопродолжения.</p>
      ) : settings.autoplay && p.queue.length > 0 && (
        <p className="muted">
          {source === 'stop'
            ? 'После последнего файла плеер остановится.'
            : source === 'library'
              ? 'Дальше — только записи из «Моих файлов», которых нет в очереди.'
              : source === 'catalog'
                ? 'Дальше — чарт Яндекс Музыки.'
                : 'Дальше — рекомендации Яндекс Музыки или чарт.'}{' '}
          <button className="link" onClick={() => configure('play')}>Настроить</button>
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
    <section className="inspector" aria-label="Боковая панель">
      <div className="section inspectorHead">
        <h2>
          {{ queue: 'Очередь', lyrics: 'Текст песни', info: 'О треке', home: 'Настроить главную' }[view]}
        </h2>
        <Icon title="Закрыть панель" icon={X} onClick={close} />
      </div>
      <div key={view} className="inspectorScroll">
        {view === 'home' ? (
          custom
        ) : view === 'queue' ? (
          <Queue {...{ p, resolve, Cover, settings, change, configure }} />
        ) : !now ? (
          <p>Выберите трек.</p>
        ) : view === 'lyrics' ? (
          <>
            <div className="hrow">
              <button className="link" onClick={experience.toggleOverlay}>
                {experience.overlay ? 'Убрать текст' : 'Текст поверх окон'}
              </button>
              <button className="link" onClick={() => configure('vocal')}>
                Вокал
              </button>
            </div>
            <Lyrics track={now} elapsed={p.elapsed} seek={p.seek} />
          </>
        ) : (
          <div className="trackInfo">
            <button onClick={focus} title="Открыть трек">
              <Cover item={now} size={400} />
            </button>
            <h2>{now.title}</h2>
            <p>{now.artist}</p>
            <label>
              Источник <strong>{p.tag || (now.file ? 'На устройстве' : 'Яндекс Музыка')}</strong>
            </label>
            <label>
              Версия <strong>{now.changed ? 'Подмена' : 'Основная'}</strong>
            </label>
            <label>
              Длительность <strong>{clock(now.seconds || p.duration)}</strong>
            </label>
            <label>
              Выход <strong>{p.device?.name || 'Системный'}</strong>
            </label>
            <Button icon={AudioLines} onClick={() => show({ kind: 'listen' })}>
              Инструменты трека
            </Button>
            <Button icon={SlidersHorizontal} onClick={() => configure('audio')}>
              Качество звука
            </Button>
            <Button icon={Maximize2} onClick={focus}>
              Открыть трек
            </Button>
          </div>
        )}
      </div>
    </section>
  )
}
