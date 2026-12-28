import { useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState } from 'react'
import {
  ChevronLeft,
  ChevronRight,
  CircleMinus,
  Heart,
  ListMusic,
  ListPlus,
  Pause,
  Play,
  SlidersVertical,
  X,
} from 'lucide-react'
import { call } from './player'
import { windowHidden } from './windowMotion'
import { IconButton as Icon } from './panels'
import { Choice } from './Choice'
import { bounded } from './transportPlan.mjs'
import { queueText } from './queueText.mjs'
import { discoverText as text } from './discoveryText.mjs'
import { discoveryAudio } from './discoveryAudio.mjs'
import {
  createDiscovery,
  discoveryKey,
  discoveryOptions,
  excludeTrack,
  onDevice,
  seedOptions,
  wheelGesture,
} from './discoveryPlan.mjs'
import './discovery.css'

export function Discover({
  p,
  account,
  chart,
  files,
  canPreview,
  liked,
  like,
  openArtist,
  show,
  change,
  settings,
  notice,
  Cover,
  close,
}) {
  const card = useRef()
  const request = useRef()
  const delayed = useRef()
  const step = useRef()
  const release = useRef()
  const wantsNext = useRef(false)
  const [stage, setStage] = useState('loading')
  const [status, setStatus] = useState('')
  const [tuning, setTuning] = useState(false)
  const [removed, setRemoved] = useState(null)
  const [audio] = useState(() => discoveryAudio(call, setStage))
  const [, refresh] = useReducer((n) => n + 1, 0)
  const make = (options, seeds) =>
    createDiscovery({
      options,
      seeds,
      chart,
      account,
      files,
      journal: p.journal,
      noRepeat: settings.noRepeat,
    })
  const [deck, setDeck] = useState(() => {
    const saved = p.discoveryReturn.current
    if (saved && !settings.privateMode && saved.expires > Date.now() && saved.uid === account?.uid)
      return saved.deck
    return make(settings.discovery)
  })
  const { options, selected, index, items } = deck
  const row = items[index]
  const track = row?.track
  const canGo = index + 1 < items.length || !deck.complete
  const active = stage === 'playing' || stage === 'loading'
  const choices = useMemo(() => {
    const list = seedOptions([
      track,
      p.active,
      ...p.history.slice(0, 6),
      ...p.queue.slice(p.index, p.index + 8),
      ...chart.slice(0, 10),
      ...files.slice(0, 10),
    ])
    const excluded = new Set(selected.map(discoveryKey))
    return list.filter(
      (item) =>
        !excluded.has(discoveryKey(item)) &&
        (options.source !== 'files' || onDevice(item)) &&
        (options.source !== 'catalog' || !item.file),
    )
  }, [deck, track, p.active?.id, p.history, p.queue, p.index, chart, files])

  function stop() {
    clearTimeout(delayed.current)
    audio.stop()
  }
  function cancel() {
    request.current?.abort()
    stop()
  }
  function exit() {
    cancel()
    release.current?.()
    close()
  }
  useLayoutEffect(() => {
    p.discoveryReturn.current = null
    release.current =
      canPreview &&
      p.openDiscovery(() => {
        cancel()
        close()
      })
    if (!release.current) {
      notice(text('blocked'))
      close()
      return
    }
    card.current.focus({ preventScroll: true })
    const gesture = wheelGesture()
    const element = card.current
    function wheel(event) {
      if (event.ctrlKey || event.metaKey) return
      event.preventDefault()
      const amount = Math.abs(event.deltaX) > Math.abs(event.deltaY) ? event.deltaX : event.deltaY
      const delta = gesture(amount * [1, 16, 500][event.deltaMode], event.timeStamp)
      if (delta) step.current(delta)
    }
    function visibility() {
      if (windowHidden()) {
        clearTimeout(delayed.current)
        audio.pause()
      }
    }
    element.addEventListener('wheel', wheel, { passive: false })
    document.addEventListener('visibilitychange', visibility)
    const off = window.music.events((name) => {
      if (name === 'window-suspended') visibility()
    })
    return () => {
      off()
      element.removeEventListener('wheel', wheel)
      document.removeEventListener('visibilitychange', visibility)
      cancel()
      release.current?.()
    }
  }, [])
  useLayoutEffect(() => {
    if (canPreview) return
    release.current?.(false)
    cancel()
    close()
  }, [canPreview])
  useEffect(() => audio.adjust(p.volume, p.rate), [p.volume, p.rate])

  async function more() {
    if (deck.busy || deck.complete || !request.current || request.current.signal.aborted) return
    const { signal } = request.current
    setStatus('searching')
    try {
      await deck.more((name, id) => bounded(signal, () => call(name, id)), signal)
      if (signal.aborted) return
      if (wantsNext.current && items[deck.index + 1]) deck.index++
      wantsNext.current = false
      setStatus('')
      refresh()
    } catch {
      if (!signal.aborted) setStatus('lost')
    }
  }
  useEffect(() => {
    const controller = new AbortController()
    request.current = controller
    return () => controller.abort()
  }, [deck])
  useEffect(() => {
    if (!status && canPreview && items.length - index <= 3) void more()
  }, [deck, items.length, index, status, canPreview])
  useEffect(() => {
    if (!row || !canPreview) return
    setStage('loading')
    // Let fast reversals settle before resolving a stream. No surrounding
    // cards are downloaded, and an abandoned card is silenced immediately.
    delayed.current = setTimeout(() => {
      if (windowHidden()) return setStage('paused')
      void audio.play(track, settings.quality, p.analyses.current)
    }, 140)
    return stop
  }, [deck, row?.key])

  function choose(i) {
    if (i < 0 || !items[i]) return
    wantsNext.current = false
    if (i === deck.index) return
    stop()
    deck.index = i
    refresh()
  }
  function move(delta) {
    if (delta > 0 && deck.index + 1 >= items.length) {
      if (deck.complete) return
      wantsNext.current = true
      return void more()
    }
    wantsNext.current = false
    choose(deck.index + delta)
  }
  step.current = move
  function play(full = false) {
    clearTimeout(delayed.current)
    if (!full && active) return audio.pause()
    void audio.play(track, settings.quality, p.analyses.current, full, !full)
  }
  function keydown(event) {
    if (event.ctrlKey || event.altKey || event.metaKey || event.target.closest('select, input')) return
    const direction = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: 1, ArrowUp: -1 }[event.key]
    if (direction) {
      if (!event.repeat) move(direction)
    } else if (event.key === 'Escape') exit()
    else if (event.code === 'Space' && !event.target.closest('button') && track) play()
    else return
    event.preventDefault()
    event.stopPropagation()
  }
  function save(next) {
    if (!settings.privateMode) change({ discovery: next })
  }
  function reset(patch, seeds = selected) {
    cancel()
    wantsNext.current = false
    const next = discoveryOptions({ ...options, ...patch })
    if (patch) save(next)
    setRemoved(null)
    setStatus('')
    setDeck(make(next, seeds))
  }
  function hide() {
    stop()
    deck.options = excludeTrack(options, track)
    save(deck.options)
    setRemoved({ row, index })
    items.splice(index, 1)
    deck.index = Math.min(index, Math.max(0, items.length - 1))
    refresh()
  }
  function restore(key) {
    const hidden = options.hidden.filter((item) => item.key !== key)
    if (removed?.row.key !== key) return reset({ hidden })
    deck.options = { ...options, hidden }
    save(deck.options)
    items.splice(removed.index, 0, removed.row)
    deck.index = removed.index
    setRemoved(null)
  }
  const fallback = () => reset({ source: 'files' }, [])
  function queue(radio) {
    const added = radio
      ? p.enqueueBatch(
          items.slice(index, index + 12).map((row) => row.track),
          { radio: true },
        )
      : p.enqueue(track)
    if (added) notice(text('added') + ' · ' + added)
    if (radio && added) exit()
  }
  function artist() {
    if (!settings.privateMode)
      p.discoveryReturn.current = { deck, expires: Date.now() + 300000, uid: account?.uid }
    openArtist(track)
  }
  const failed = status === 'lost' || stage === 'offline'
  return (
    <section className="discovery" aria-label={text('open')}>
      <div className="hero nocturne discoveryCard" onKeyDown={keydown} tabIndex={-1} ref={card}>
        <div className="discoveryTop">
          <strong>{text('open')}</strong>
          <span className="grow" role="status">
            {track && (wantsNext.current && status ? text(status) : text(row.reason) + ' · ' + text(stage))}
          </span>
          <Icon
            icon={SlidersVertical}
            title={text('options')}
            aria-expanded={tuning}
            onClick={() => setTuning(!tuning)}
          />
          <Icon icon={X} title={text('close')} onClick={exit} />
        </div>
        {track ? (
          <div className="discoveryBody">
            <button
              className="discoveryArt"
              aria-label={text(active ? 'pause' : 'play')}
              onClick={() => play()}
            >
              <Cover item={track} size={400} />
            </button>
            <div className="discoveryMain">
              <strong title={track.title}>
                {track.title}
                {track.version && ' · ' + track.version}
              </strong>
              <button disabled={!track.artistId && !track.file} onClick={artist}>
                {track.artist}
              </button>
              <div className="discoveryControls">
                <Icon icon={ChevronLeft} title={text('prev')} disabled={!index} onClick={() => move(-1)} />
                <Icon
                  icon={active ? Pause : Play}
                  title={text(active ? 'pause' : 'play')}
                  filled
                  onClick={() => play()}
                />
                <Icon icon={ChevronRight} title={text('next')} disabled={!canGo} onClick={() => move(1)} />
                <button className="link" onClick={() => play(true)}>
                  {text('start')}
                </button>
              </div>
            </div>
            <div className="discoveryActions">
              <Icon
                icon={Heart}
                title={text(liked(track) ? 'unheart' : 'heart')}
                filled={liked(track)}
                onClick={() => like(track)}
              />
              <Icon
                icon={ListMusic}
                title={text('playlist')}
                onClick={() => show({ kind: 'add', item: track })}
              />
              <Icon icon={ListPlus} title={text('enqueue')} onClick={() => queue(false)} />
              <Icon icon={CircleMinus} title={text('less')} onClick={hide} />
            </div>
          </div>
        ) : (
          <p className="discoveryEmpty" role="status">
            {text(status || (deck.complete ? 'empty' : 'searching'))}
          </p>
        )}
      </div>
      {(failed || removed) && (
        <div className="discoveryNotice">
          {failed && (
            <>
              <small>{text(status === 'lost' ? status : stage)}</small>
              <button className="link" onClick={() => (status === 'lost' ? more() : play())}>
                {text('retry')}
              </button>
              {!!files.length && options.source !== 'files' && (
                <button className="link" onClick={fallback}>
                  {text('fallback')}
                </button>
              )}
            </>
          )}
          {removed && (
            <button className="link" onClick={() => restore(removed.row.key)}>
              {text('restore')} · {removed.row.track.title}
            </button>
          )}
        </div>
      )}
      {tuning && (
        <div className="discoveryTune panel">
          <div className="discoveryFields">
            <Choice
              aria-label={text('source')}
              value={options.source}
              onChange={(e) => reset({ source: e.target.value })}
            >
              {['all', 'files', 'catalog'].map((id) => (
                <option value={id} key={id}>
                  {text(id)}
                </option>
              ))}
            </Choice>
            <Choice
              aria-label={text('duration')}
              value={options.minutes}
              onChange={(e) => reset({ minutes: Number(e.target.value) })}
            >
              <option value="0">{text('any')}</option>
              {[3, 5, 10].map((n) => (
                <option key={n} value={n}>
                  {text('upTo')} {n} {text('min')}
                </option>
              ))}
            </Choice>
            {track && (
              <button className="link" onClick={() => reset(null, [track])}>
                {text('tune')}
              </button>
            )}
            {!!items[index] && p.queue.length > 0 && (
              <button className="link" onClick={() => queue(true)}>
                {queueText('nextRadio')}
              </button>
            )}
          </div>
          <div className="discoveryFields">
            <small>{text('prompted')}</small>
            {selected.length < 4 && choices.length > 0 && (
              <Choice
                aria-label={text('pick')}
                value=""
                onChange={(e) => reset(null, [...selected, choices[Number(e.target.value)]])}
              >
                <option disabled value="">
                  {text('pick')}
                </option>
                {choices.map((item, i) => (
                  <option value={i} key={item.id}>
                    {item.artist} · {item.title}
                  </option>
                ))}
              </Choice>
            )}
            {selected.map((item, i) => (
              <button
                className="discoverySeed"
                key={item.id}
                title={text('remove') + ' · ' + item.title}
                onClick={() =>
                  reset(
                    null,
                    selected.filter((_, n) => n !== i),
                  )
                }
              >
                {item.title}
                <X size={14} />
              </button>
            ))}
            {!!selected.length && (
              <button className="link" onClick={() => reset(null, [])}>
                {text('reset')}
              </button>
            )}
          </div>
          {!!selected.length && !!items.length && (
            <div className="discoveryPicks" role="group" aria-label={text('first')}>
              {items.slice(0, 4).map(({ track, key }, i) => (
                <button className="names" key={key} aria-pressed={i === index} onClick={() => choose(i)}>
                  <strong>{track.title}</strong>
                  <small>{track.artist}</small>
                </button>
              ))}
            </div>
          )}
          {settings.privateMode && <small>{text('privacy')}</small>}
          {!!options.hidden.length && (
            <details>
              <summary>
                {text('hidden')} · {options.hidden.length}
              </summary>
              {options.hidden.map(({ key, name }) => (
                <button key={key} className="link" onClick={() => restore(key)}>
                  {name} · {text('restore')}
                </button>
              ))}
            </details>
          )}
        </div>
      )}
    </section>
  )
}
