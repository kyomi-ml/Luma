import { Choice } from './Choice'
import { tr } from './uiText.mjs'
import { useState, useRef, useEffect } from 'react'
import { ChevronDown, FolderOpen, Square, Play } from 'lucide-react'
import { Button, Tabs, Lyrics } from './panels'
import { call, clock } from './player'
import './listening.css'
import { Turntable, VinylOptions } from './Turntable.jsx'
import { finishes } from './turntable.mjs'

export function SilverSettings({ settings, change }) {
  return (
    <>
      <label className="field">{tr("Палитра")}<Choice value={settings.silver || 'graphite'} onChange={(e) => change({ silver: e.target.value })}>
          <option value="black">{tr("Чёрный")}</option>
          <option value="graphite">{tr("Графит")}</option>
          <option value="silver">{tr("Серебро")}</option>
        </Choice>
      </label>
      {!settings.solid && (
        <label className="field">{tr("Прозрачность стекла · ")}{settings.glass ?? 100} %
          <input
            type="range"
            min="0"
            max="100"
            value={settings.glass ?? 100}
            onChange={(e) => change({ glass: e.target.valueAsNumber })}
          />
        </label>
      )}
    </>
  )
}

export function ListeningRoom({ p, now, settings, change, motion, Cover, close }) {
  const gesture = useRef(null)
  const mode = ['Винил', 'Текст'].includes(settings.stage) ? settings.stage : 'Обложка'
  const lyrics = mode === 'Текст'
  const vinyl = mode === 'Винил'
  const material = typeof settings.vinylFinish === 'string' && Object.hasOwn(finishes, settings.vinylFinish)
    ? settings.vinylFinish
    : 'black'
  const artwork = settings.vinylArtwork !== false
  const exit = useRef()
  useEffect(() => {
    exit.current?.focus({ preventScroll: true })
  }, [])
  return (
    <section
      className={'focus room' + (lyrics ? ' withText' : '')}
      data-vinyl={vinyl || undefined}
      aria-label={tr("Экран трека")}
      onPointerDown={(e) => {
        gesture.current = e.target.closest('button,.lyricView,input') ? null : e.clientY
      }}
      onPointerUp={(e) => {
        if (gesture.current != null && e.clientY - gesture.current > 100) close()
        gesture.current = null
      }}
    >
      <button ref={exit} aria-label={tr("Вернуться к списку")} onClick={close}>
        <ChevronDown />
      </button>
      <div className="roomBar">
        <Tabs
          label={tr("Экран трека")}
          values={['Обложка', 'Винил', 'Текст']}
          value={mode}
          onChange={(stage) => change({ stage })}
        />
      </div>
      <div className="roomBody">
        <div className="roomInfo">
          {vinyl ? (
            <Turntable {...{ p, material, artwork, Cover }} track={now} motion={motion && settings.artMotion !== false} />
          ) : (
            <Cover item={now} size={400} />
          )}
          <h1 className="truncate">{now.title}</h1>
          <p className="truncate">{now.artist}</p>
          <small>
            {p.tag || tr(now.file ? 'На устройстве' : 'Яндекс Музыка')} · {clock(now.seconds || p.duration)}
          </small>
          {vinyl && <VinylOptions {...{ material, artwork, change }} />}
        </div>
        {lyrics && <Lyrics track={now} elapsed={p.elapsed} seek={p.seek} />}
      </div>
    </section>
  )
}

export function Compare({ track, entry, patch, p, settings, save }) {
  const [other, setOther] = useState(patch?.file ? patch : null)
  const [variant, setVariant] = useState(patch?.file ? 'custom' : entry?.audio ? 'original' : 'custom')
  const [start, setStart] = useState(0)
  const [offset, setOffset] = useState(Number(patch?.compareOffset) || 0)
  const [duration, setDuration] = useState(10)
  const [playing, setPlaying] = useState('')
  const [error, setError] = useState('')
  const current = useRef(null)
  function stop() {
    const a = current.current
    if (!a) return
    current.current = null
    a.onended = a.onerror = a.ontimeupdate = a.onloadedmetadata = null
    a.pause()
    a.removeAttribute('src')
    a.load()
    setPlaying('')
  }
  useEffect(() => stop, [])
  useEffect(() => {
    if (p.playing) stop()
  }, [p.playing])
  const b = variant === 'custom' ? other : entry
  async function pick() {
    stop()
    try {
      const [file] = await call('pick', 'audio')
      if (file) {
        setOther(file)
        setVariant('custom')
        setError('')
      }
    } catch {
      setError('Не удалось открыть файл. Выберите другую запись.')
    }
  }
  async function preview(id) {
    stop()
    setError('')
    if (playing === id) return
    if (p.playing || p.loading) p.toggle()
    const file = id === 'A' ? track.file : b?.file
    const from = start + (id === 'B' ? offset : 0)
    if (from < 0) {
      setError('Начало фрагмента раньше начала записи. Уменьшите сдвиг.')
      return
    }
    const a = (current.current = new Audio())
    a.volume = Math.min(0.85, p.volume)
    setPlaying(id)
    const fail = (msg) => {
      if (current.current !== a) return
      stop()
      setError(msg || 'Версия недоступна. Проверьте файл или подключение и выберите другую запись.')
    }
    try {
      const url = file
        ? await call('fileUrl', file)
        : (await call('stream', track.id, id === 'B', settings.quality)).url
      if (current.current !== a) return
      a.onerror = () => fail()
      a.onended = stop
      a.ontimeupdate = () => {
        if (a.currentTime >= from + duration) stop()
      }
      a.onloadedmetadata = () => {
        if (from >= a.duration) return fail(tr("Запись короче выбранного фрагмента. Сдвиньте начало."))
        a.currentTime = from
        a.play().catch(() => fail())
      }
      a.src = url
    } catch {
      fail()
    }
  }
  return (
    <div className="comparison">
      <h3>{tr("Сравнить фрагмент")}</h3>
      <div className="hrow">
        <span className="truncate grow">A · {track.title}</span>
        <Button icon={FolderOpen} onClick={pick}>{tr("Открыть файл B")}</Button>
      </div>
      <label className="field">
        B
        <Choice
          aria-label={tr("Запись B")}
          value={variant}
          onChange={(e) => {
            stop()
            setVariant(e.target.value)
          }}
        >
          <option value="custom">{other?.filename || other?.title || tr('Выберите свой файл')}</option>
          {entry?.audio && <option value="original">{tr("Другая версия")}</option>}
        </Choice>
      </label>
      <div className="clipFields" onChange={stop}>
        <label>{tr("Начало, с")}<input
            type="number"
            min="0"
            max="604800"
            value={start}
            onChange={(e) => setStart(Math.max(0, +e.target.value))}
          />
        </label>
        <label>{tr("Сдвиг B, с")}<input type="number" step=".1" value={offset} onChange={(e) => setOffset(+e.target.value)} />
        </label>
        <label>{tr("Длина, с")}<Choice value={duration} onChange={(e) => setDuration(+e.target.value)}>
            {[5, 10, 15, 30].map((v) => (
              <option key={v}>{v}</option>
            ))}
          </Choice>
        </label>
      </div>
      <div className="hrow actions">
        {['A', 'B'].map((id) => (
          <Button
            key={id}
            disabled={id === 'B' && !b}
            icon={playing === id ? Square : Play}
            onClick={() => preview(id)}
          >
            {id}
          </Button>
        ))}
        <Button
          disabled={!b}
          onClick={() => {
            stop()
            save(variant, other, offset)
          }}
        >{tr("Выбрать B")}</Button>
      </div>
      <small role="status">
        {tr(error) ||
          (playing ? tr('Играет ') + playing + ' · ' + duration + tr(' с') : tr('Основная очередь останется на паузе.'))}
      </small>
    </div>
  )
}
