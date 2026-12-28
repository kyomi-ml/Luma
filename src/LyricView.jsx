import { lazy, Suspense, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { NotebookPen, SlidersHorizontal } from 'lucide-react'
import { Choice } from './Choice'
import { LyricsContext, useLyricDocument, useLyricMoment } from './lyricLibrary'
import { lyricText as t } from './lyricText.mjs'
import { clock } from './player'
import './lyrics.css'

const Workspace = lazy(() => import('./LyricWorkspace'))

function centerLyric(box, animate) {
  if (document.hidden || document.documentElement.hasAttribute('data-window-zoom')) return
  const active = box?.querySelector('.current')
  if (!active) return
  const height = box.clientHeight
  const top = active.offsetTop + (active.offsetHeight - height) / 2
  // Only short line changes animate. A large seek immediately lands on its destination.
  const smooth =
    animate &&
    Math.abs(top - box.scrollTop) < height / 2 &&
    !box.closest('[data-still]') &&
    !matchMedia('(prefers-reduced-motion: reduce)').matches
  box.scrollTo({ top, behavior: smooth ? 'smooth' : 'instant' })
}

function WorkspaceDialog({ mode, close }) {
  return (
    <Suspense fallback={<small role="status">{t('loading')}</small>}>
      <Workspace initial={mode} close={close} />
    </Suspense>
  )
}

export function TimelineButton() {
  const library = useContext(LyricsContext)
  const [open, show] = useState(false)
  const markers = useMemo(
    () => [...library.chapters, ...library.notes].sort((a, b) => a.time - b.time),
    [library.chapters, library.notes],
  )
  return (
    <>
      <div className="lyricMarkers">
        <button className="link" onClick={() => show(true)}>
          <NotebookPen aria-hidden="true" />
          {t('timeline')}
        </button>
        {markers.length > 0 && (
          <Choice
            aria-label={t('navigation')}
            value=""
            onChange={(event) => {
              if (event.target.value) library.jump(markers[Number(event.target.value)].time)
            }}
          >
            <option disabled value="">
              {t('navigation')}
            </option>
            {markers.map((item, i) => (
              <option key={i} value={i}>
                {clock(item.time)} · {item.title || item.text || t('noteDefault')}
              </option>
            ))}
          </Choice>
        )}
      </div>
      {open && <WorkspaceDialog key={library.key} mode="markers" close={() => show(false)} />}
    </>
  )
}

export function LyricSheet({ doc, partial, tools }) {
  const library = useContext(LyricsContext)
  const list = useRef()
  const [follow, setFollow] = useState(true)
  const { index, word, count } = useLyricMoment(doc, library.player)
  const [open, show] = useState(false)
  // Playback only swaps classes. Avoid rebuilding every line and word on each tick.
  const lines = useMemo(
    () =>
      doc.rows.map((row, i) => {
        if (row.section)
          return (
            <p key={i} className="lyricSection">
              {row.text}
            </p>
          )
        if (row.time == null || !row.text) return <p key={i}>{row.text}</p>
        return (
          <button key={i} type="button" data-time={row.time}>
            {row.words ? row.words.map((part, j) => <span key={j}>{part.text}</span>) : row.text}
          </button>
        )
      }),
    [doc],
  )

  useLayoutEffect(() => {
    const active = list.current.children[index]
    if (!active) return
    active.classList.add('current')
    active.setAttribute('aria-current', 'true')
    return () => {
      active.classList.remove('current')
      active.removeAttribute('aria-current')
    }
  }, [index, doc])
  useLayoutEffect(() => {
    const active = list.current.children[index]?.children[word]
    if (!active?.textContent) return
    active.classList.add('lyricWord')
    return () => active.classList.remove('lyricWord')
  }, [index, word, doc])
  useLayoutEffect(() => {
    if (follow) centerLyric(list.current, true)
  }, [index, follow, doc])
  useEffect(() => {
    if (!follow) return
    const align = () => centerLyric(list.current, false)
    window.addEventListener('window-zoom-end', align)
    document.addEventListener('visibilitychange', align)
    return () => {
      window.removeEventListener('window-zoom-end', align)
      document.removeEventListener('visibilitychange', align)
    }
  }, [follow])

  function browse() {
    if (!follow) return
    const box = list.current
    box.scrollTo({ top: box.scrollTop, behavior: 'instant' })
    setFollow(false)
  }

  return (
    <div className="lyricView">
      {tools && (
        <div className="lyricToolbar">
          <button className="link" aria-label={t('tools')} title={t('tools')} onClick={() => show(true)}>
            <SlidersHorizontal aria-hidden="true" />
            {t(library.source)}
          </button>
          {doc.sections.length > 0 && (
            <Choice
              aria-label={t('parts')}
              value=""
              onChange={(event) => {
                if (!event.target.value) return
                const part = doc.sections[Number(event.target.value)]
                if (part.jump != null) {
                  library.jump(part.jump)
                  setFollow(true)
                } else {
                  browse()
                  const target = list.current.children[part.index]
                  list.current.scrollTo({ top: target.offsetTop, behavior: 'instant' })
                }
              }}
            >
              <option disabled value="">
                {t('parts')}
              </option>
              {doc.sections.map((part, i) => (
                <option value={i} key={i}>
                  {part.text}
                </option>
              ))}
            </Choice>
          )}
        </div>
      )}
      <div
        className="lyrics"
        ref={list}
        onWheel={browse}
        onTouchMove={browse}
        onClick={(event) => {
          const button = event.target.closest('button[data-time]')
          if (button) library.jump(Number(button.dataset.time))
        }}
      >
        {doc.limited ? t('size') : lines.length ? lines : partial}
      </div>
      {follow && count > 0 && (
        <small className="lyricCountdown" role="timer">
          {t('count', count)}
        </small>
      )}
      {!follow && index >= 0 && (
        <button
          className="returnLine"
          onClick={() => {
            setFollow(true)
            list.current.querySelector('.current')?.focus({ preventScroll: true })
          }}
        >
          {t('follow')}
        </button>
      )}
      {open && <WorkspaceDialog key={library.key} mode="text" close={() => show(false)} />}
    </div>
  )
}

export function Lyrics() {
  const library = useContext(LyricsContext)
  const { doc, text } = useLyricDocument(library)
  const message = t(text == null ? 'loading' : library.source === 'embedded' ? 'emptyEmbedded' : 'noLyrics')
  return <LyricSheet key={library.key} doc={doc} partial={message} tools />
}
