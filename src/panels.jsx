import { tr } from './uiText.mjs'
import React, { createContext, useContext, useEffect, useState, useRef } from 'react'
import { X, ArrowUp, ArrowDown, Trash2, FolderOpen, ImagePlus, RotateCcw, Check } from 'lucide-react'
import { GlassTabs } from './components/liquid-glass/glass-tabs'
import { GlassButton } from './components/liquid-glass/glass-button'
import { call, engine } from './player'
import { effects, frequencies, presets, defaultEQ } from './audio'
import { Spectrum } from './graphics'
import { ParametricEQ } from './ParametricEQ'
import { Choice } from './Choice'
export const PagePills = createContext(false)
export function Button({ children, icon: Icon, primary = false, ...props }) {
  return (
    <GlassButton
      pagePill={useContext(PagePills) && !primary}
      {...props}
      className={'round ' + (primary ? 'primary' : '')}
      material={primary ? 'tinted' : 'clear'}
      tint={0.44}
      iconPosition="start"
      icon={Icon ? <Icon /> : null}
    >
      {children}
    </GlassButton>
  )
}
export function Tabs({ values, value, onChange, label }) {
  return (
    <GlassTabs
      aria-label={label}
      options={values.map((v) => ({ label: tr(v), value: v }))}
      value={value}
      onValueChange={onChange}
      highlightClassName="bg-neutral-600"
    />
  )
}
export function IconButton({ title, icon: Icon, active, filled, ...props }) {
  return (
    <button aria-label={title} title={title} className={'icon ' + (active ? 'active' : '')} {...props}>
      <Icon fill={filled ? 'currentColor' : 'none'} />
    </button>
  )
}
export function Modal({ title, close, children, wide = false }) {
  const ref = useRef()
  useEffect(() => {
    const dialog = ref.current
    dialog.showModal()
    return () => dialog.close()
  }, [])
  return (
    <dialog
      ref={ref}
      className={wide ? 'wide' : ''}
      aria-label={title}
      onCancel={(e) => {
        e.preventDefault()
        close()
      }}
      onClick={(e) => {
        if (e.target === ref.current) close()
      }}
    >
      <div className="dialogBody">
        <div className="section">
          <h2>{title}</h2>
          <IconButton icon={X} title={tr("Закрыть")} onClick={close} />
        </div>
        {children}
      </div>
    </dialog>
  )
}
export function Switch({ label, value, onChange }) {
  return (
    <label className="field">
      {tr(label)}
      <input type="checkbox" role="switch" checked={!!value} onChange={(e) => onChange(e.target.checked)} />
    </label>
  )
}
export function Equalizer({ player: p }) {
  const eq = p.eq
  const change = (opts) => p.setEq({ ...eq, ...opts })
  return (
    <>
      <div className="section">
        <Tabs
          label={tr("Полосы")}
          values={['6 полос', '12 полос']}
          value={eq.bands + ' полос'}
          onChange={(v) => change({ bands: parseInt(v) })}
        />
        <Choice
          aria-label={tr("Пресет")}
          value={Object.keys(presets).find((k) => presets[k].every((v, i) => v === eq.gains[i])) || ''}
          onChange={(e) => change({ gains: presets[e.target.value] })}
        >
          <option value="" disabled>{tr("Свой")}</option>
          {Object.keys(presets).map((v) => (
            <option key={v} value={v}>{tr(v)}</option>
          ))}
        </Choice>
        <IconButton
          title={tr("Сбросить")}
          icon={RotateCcw}
          onClick={() => {
            p.setEq(defaultEQ)
            p.setCenter(0)
          }}
        />
      </div>
      {p.direct ? (
        <p role="status">{tr('WASAPI Direct обходит эффекты. Настройки EQ применятся при обычном воспроизведении.')}</p>
      ) : <Spectrum engine={engine} playing={p.playing} />}
      <div className="bands">
        {frequencies.map((f, i) =>
          eq.bands === 12 || i % 2 === 0 ? (
            <label key={f}>
              {eq.gains[i] > 0 ? '+' : ''}
              {eq.gains[i]}
              <input
                type="range"
                min="-12"
                max="12"
                value={eq.gains[i]}
                onChange={(e) => change({ gains: eq.gains.map((v, j) => (j === i ? +e.target.value : v)) })}
              />
              {f >= 1000 ? f / 1000 + 'k' : f}
            </label>
          ) : null,
        )}
      </div>
      <label className="field">{tr("Эффект")}<Choice value={eq.effect} onChange={(e) => change({ effect: e.target.value })}>
          {effects.map((v) => (
            <option key={v} value={v}>{tr(v)}</option>
          ))}
        </Choice>
      </label>
      <ParametricEQ eq={eq} change={change} />
      <Switch label={tr("Автоматическое предусиление")} value={eq.auto} onChange={(auto) => change({ auto })} />
      {!eq.auto && (
        <label className="field">{tr("Усиление · ")}{eq.preamp}{tr(" дБ")}<input
            type="range"
            min="-12"
            max="12"
            value={eq.preamp}
            onChange={(e) => change({ preamp: +e.target.value })}
          />
        </label>
      )}
      <Switch label={tr("Лимитер")} value={eq.limiter} onChange={(limiter) => change({ limiter })} />
    </>
  )
}
export function Lyrics({ track, elapsed, seek }) {
  const [text, set] = useState('')
  const line = useRef()
  const [follow, setFollow] = useState(true)
  useEffect(() => {
    setFollow(true)
    let live = true
    set('')
    if (track.file) set(track.lyrics || tr('В файле нет текста'))
    else
      call('lyrics', track.id, !!track.audio)
        .then((v) => {
          if (live) set(v)
        })
        .catch(() => {
          if (live) set(tr('Текст недоступен для этой записи'))
        })
    return () => {
      live = false
    }
  }, [track.id, track.audio, track.file])
  const rows = React.useMemo(
    () =>
      text.split(/\r?\n/).map((s) => {
        const m = s.match(/^\[(\d+):([\d.]+)\](.*)/)
        return m ? { time: +m[1] * 60 + Number(m[2]), text: m[3] } : { text: s }
      }),
    [text],
  )
  const current = rows.findLastIndex((r) => r.time <= elapsed)
  useEffect(() => {
    if (follow)
      line.current?.scrollIntoView({
        block: 'center',
        behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth',
      })
  }, [current, follow])
  return (
    <div className="lyricView" onWheel={() => setFollow(false)} onTouchMove={() => setFollow(false)}>
      {!follow && current >= 0 && (
        <button className="returnLine" onClick={() => setFollow(true)}>{tr("К текущей строке")}</button>
      )}
      <div className="lyrics">
        {!text
          ? tr("Загрузка…")
          : rows.map((r, i) =>
              r.time == null ? (
                <p key={i}>
                  {r.text}
                </p>
              ) : (
                <button
                  key={i}
                  className={current === i ? 'current' : ''}
                  ref={current === i ? line : null}
                  onClick={() => seek(r.time)}
                >
                  {r.text}
                </button>
              ),
            )}
      </div>
    </div>
  )
}
export function Editor({ item, save, reset, notice, isAlbum }) {
  const [value, set] = useState({ ...item })
  const change = (patch) => set((v) => ({ ...v, ...patch }))
  async function pick(type) {
    try {
      const data = await call('pick', type)
      if (!data.length) return
      if (type === 'cover') change({ cover: data[0] })
      else if (isAlbum) change({ tracks: [...value.tracks, ...data] })
      else
        change({
          file: data[0].file,
          seconds: data[0].seconds,
          filename: data[0].title,
          format: data[0].format,
          replayGain: data[0].replayGain,
          lyrics: data[0].lyrics,
        })
    } catch (e) {
      notice(e.message)
    }
  }
  function move(i, delta) {
    const tracks = value.tracks.slice()
    const [row] = tracks.splice(i, 1)
    if (delta !== null) tracks.splice(i + delta, 0, row)
    change({ tracks })
  }
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        save(value)
      }}
    >
      <div className="hrow editFields">
        <button type="button" className="pickCover" title={tr("Изменить обложку")} onClick={() => pick('cover')}>
          {value.cover && <img src={value.cover} />}
          <ImagePlus />
        </button>
        <div className="grow">
          <input
            required
            placeholder={tr("Название")}
            aria-label={tr("Название")}
            value={value.title || ''}
            onChange={(e) => change({ title: e.target.value })}
          />
          {item.kind !== 'list' && (
            <input
              placeholder={tr("Исполнитель")}
              aria-label={tr("Исполнитель")}
              value={value.artist || ''}
              onChange={(e) => change({ artist: e.target.value })}
            />
          )}
        </div>
      </div>
      <div className="hrow">
        <Button icon={FolderOpen} onClick={() => pick(isAlbum ? 'files' : 'audio')}>
          {isAlbum ? tr("Добавить треки") : tr("Выбрать аудио")}
        </Button>
        <small>{value.filename}</small>
      </div>
      {isAlbum ? (
        <div className="editList">
          {value.tracks.map((t, i) => (
            <div className="hrow" key={i}>
              <span className="grow truncate">{t.title}</span>
              <IconButton
                type="button"
                title={tr("Выше")}
                icon={ArrowUp}
                disabled={!i}
                onClick={() => move(i, -1)}
              />
              <IconButton
                type="button"
                title={tr("Ниже")}
                icon={ArrowDown}
                disabled={i === value.tracks.length - 1}
                onClick={() => move(i, 1)}
              />
              <IconButton type="button" title={tr("Убрать")} icon={Trash2} onClick={() => move(i, null)} />
            </div>
          ))}
        </div>
      ) : (
        /^\d+$/.test(item.id) && (
          <button type="button" className="link" onClick={() => call('open', 'report', item.id)}>{tr("Сообщить о цензуре на GitHub ↗")}</button>
        )
      )}
      <div className="section">
        <button type="button" onClick={reset}>
          {item.kind === 'list' ? tr("Отмена") : tr("Сбросить подмену")}
        </button>
        <Button primary type="submit" icon={Check}>{tr("Сохранить")}</Button>
      </div>
    </form>
  )
}
