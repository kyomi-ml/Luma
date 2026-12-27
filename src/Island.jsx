import { tr } from './uiText.mjs'
import { LoaderCircle, Maximize2, Pause, Play, SkipBack, SkipForward } from 'lucide-react'
import { GlassLayer } from './components/liquid-glass/glass-layer'
import { WindowButtons } from './WindowButtons'
import { call, clock } from './player'
import './island.css'

function timestamp(seconds) {
  return seconds < 3600
    ? clock(seconds)
    : Math.floor(seconds / 3600) + ':' + clock(seconds % 3600).padStart(5, '0')
}

export function Island({ p, Cover, optics, motion, notice }) {
  const track = p.selected
  const length = p.duration || track?.seconds
  const duration = Number.isFinite(length) && length > 0 ? length : 0
  const elapsed = Number.isFinite(p.elapsed) ? Math.min(duration || Infinity, Math.max(0, p.elapsed)) : 0
  const timing = timestamp(elapsed) + (duration ? ' / ' + timestamp(duration) : '')
  const status = !track ? 'Нет трека' : p.loading ? 'Загрузка' : p.playing ? 'Играет' : 'Пауза'
  const restore = () => call('window', 'restore').catch(() => notice(tr("Не удалось развернуть плеер")))
  return (
    <footer className="island panel" aria-label={tr("Мини-плеер Island")} data-glass-host="">
      <GlassLayer material="clear" tint={0.45} blur={3} optics={optics} swell={false} pull={false} />
      <WindowButtons mini />
      <button className="islandArt" aria-label={tr("Вернуться к плееру")} onClick={restore}>
        <Cover item={track} />
      </button>
      <div className="islandTrack">
        <strong dir="auto" title={track?.title} className="truncate">
          {track?.title || 'noctlume'}
        </strong>
        <span dir="auto" title={track?.artist} className="truncate">
          {track ? track.artist || tr("Без исполнителя") : tr("Выберите музыку")}
        </span>
        <div className="islandStatus">
          <span role="status">{tr(status)}</span>
          {track && (
            <span className="islandTime" title={timing}>
              {timing}
            </span>
          )}
        </div>
      </div>
      <div className="islandTransport" role="group" aria-label={tr("Воспроизведение")}>
        <button
          className="islandWing"
          title={tr("Предыдущий")}
          aria-label={tr("Предыдущий")}
          disabled={!track}
          onClick={() => p.step(-1)}
        >
          <SkipBack fill="currentColor" />
        </button>
        <button
          className="mainPlay"
          aria-label={p.playing ? tr("Пауза") : tr("Играть")}
          disabled={!track}
          onClick={p.toggle}
          data-glass-host=""
        >
          <GlassLayer material="tinted" pulse={motion && p.playing ? 1 : 0} />
          {p.loading ? (
            <LoaderCircle className="spin" />
          ) : p.playing ? (
            <Pause fill="currentColor" />
          ) : (
            <Play fill="currentColor" />
          )}
        </button>
        <button
          className="islandWing"
          title={tr("Следующий")}
          aria-label={tr("Следующий")}
          disabled={!track}
          onClick={() => p.step()}
        >
          <SkipForward fill="currentColor" />
        </button>
      </div>
      <button
        className="islandReturn"
        title={tr("Развернуть плеер")}
        aria-label={tr("Развернуть плеер")}
        aria-keyshortcuts="Escape"
        onClick={restore}
      >
        <Maximize2 />
      </button>
      <input
        className="widgetSeek"
        aria-label={tr("Перемотка")}
        type="range"
        min="0"
        max={duration || 1}
        step=".1"
        value={duration ? elapsed : 0}
        aria-valuetext={timing}
        disabled={!p.duration || !duration || p.loading}
        onChange={(e) => p.seek(+e.target.value)}
        style={{ '--fill': (duration ? (elapsed / duration) * 100 : 0) + '%' }}
      />
    </footer>
  )
}
