import { useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState } from 'react'
import { Check, Crosshair, Eye, Gauge, Redo2, Undo2 } from 'lucide-react'
import { Button, IconButton } from './panels'
import { Choice } from './Choice'
import { LyricSheet } from './LyricView'
import { lyricHistory, stampLyric, stampTarget, startHistory } from './lyricEditing.mjs'
import { lrcTime, lyricBytes, lyricDocument, maxLyricBytes, serializeLyrics } from './lyricTiming.mjs'
import { lyricText as t } from './lyricText.mjs'

function Rescale({ library, text, doc, change, back }) {
  const { duration, record, source } = library
  const [basis, setBasis] = useState(String(doc.length || record[source]?.duration || duration || ''))
  const ratio = duration / Number(basis)
  const valid = Number.isFinite(ratio) && ratio > 0 && duration > 0
  const preview = useMemo(
    () => (valid ? lyricDocument(text, { scale: ratio, duration }) : null),
    [valid, ratio, text, duration],
  )
  const ready = preview?.timed.length && !preview.issues.length
  return (
    <div className="ltPage">
      <strong>{t('rescale')}</strong>
      <small>{t('originalDuration')}</small>
      <div className="ltRow">
        <label>
          {t('seconds')}
          <input
            type="number"
            step="0.001"
            min="0.001"
            max="604800"
            value={basis}
            onChange={(e) => setBasis(e.target.value)}
          />
        </label>
        <output>→ {lrcTime(duration)}</output>
      </div>
      {ready ? (
        <div className="ltSample">
          {['first', 'last'].map((key, i) => {
            const k = i === 0 ? 0 : -1
            return (
              <div className="ltRow" key={key}>
                <span>{t(key)}</span>
                <output>
                  {lrcTime(doc.timed.at(k).time)} → {lrcTime(preview.timed.at(k).time)}
                </output>
              </div>
            )
          })}
        </div>
      ) : (
        <small role="alert">{t('scaleError')}</small>
      )}
      <div className="ltRow">
        <Button onClick={back}>{t('cancel')}</Button>
        <Button primary disabled={!ready} onClick={() => change(serializeLyrics(preview))}>
          {t('fit')}
        </Button>
      </div>
    </div>
  )
}

export default function LyricEditor({ library, finish }) {
  const { edit, record, source, player, duration } = library
  // Only a personal file or personal draft can seed the editable copy.
  const selected = library.local || source === 'embedded' ? library.text : ''
  const [history, dispatch] = useReducer(
    lyricHistory,
    record.draft?.text ?? (selected || record.personal?.text || ''),
    startHistory,
  )
  const [mode, choose] = useState('line')
  const [view, setView] = useState('edit')
  const [message, setMessage] = useState('')
  const field = useRef()
  const pending = useRef(null)
  const locate = useRef(null)
  const { text, cursor } = history.now
  const doc = useMemo(() => lyricDocument(text, { duration }), [text, duration])
  const target = useMemo(
    () => (doc.limited ? null : stampTarget(text, cursor, mode)),
    [text, cursor, mode, doc.limited],
  )
  const problem = doc.issues[0]

  function draft() {
    if (pending.current != null) {
      edit({ draft: { text: pending.current } })
      pending.current = null
    }
  }
  useEffect(() => {
    if (pending.current == null) return
    const handle = setTimeout(draft, 550)
    return () => clearTimeout(handle)
  }, [text])
  useLayoutEffect(() => {
    window.addEventListener('checkpoint', draft)
    return () => {
      window.removeEventListener('checkpoint', draft)
      draft()
    }
  }, [edit])
  useLayoutEffect(() => {
    const line = locate.current
    if (line == null || !field.current) return
    locate.current = null
    const lines = text.split('\n')
    let offset = 0
    for (let i = 0; i < Math.min(line, lines.length); i++) offset += lines[i].length + 1
    field.current.setSelectionRange(offset, offset, 'forward')
    const height = parseFloat(getComputedStyle(field.current).lineHeight)
    field.current.scrollTop = Math.max(0, line * height - field.current.clientHeight / 2)
  }, [cursor, text, view])

  function change(next, focusLine = false) {
    if (lyricBytes(next.text) > maxLyricBytes) {
      setMessage(t('size'))
      return
    }
    pending.current = next.text
    if (focusLine) locate.current = next.cursor?.line ?? 0
    dispatch({ type: 'change', next })
    setMessage('')
  }
  function move(line, focusLine = true) {
    if (focusLine) locate.current = line
    dispatch({ type: 'cursor', cursor: { line, word: 0 } })
  }
  function historyStep(type) {
    const next = type === 'undo' ? history.past.at(-1) : history.future.at(-1)
    if (!next) return
    pending.current = next.text
    locate.current = next.cursor.line
    dispatch({ type })
    setMessage('')
  }
  function stamp() {
    if (!target || player.loading) return
    const next = stampLyric(text, target, mode, player.playbackTime(), doc.offset)
    if (next) change(next, true)
  }
  function apply() {
    if (problem || !text.trim()) return
    pending.current = null
    edit({
      personal: { text, duration },
      source: 'personal',
      draft: null,
      showCaption: false,
      offsets: { ...record.offsets, personal: 0 },
    })
    finish()
  }
  function keys(event) {
    if (event.nativeEvent.isComposing || !(event.ctrlKey || event.metaKey)) return
    const { code } = event
    if (!['Enter', 'KeyZ', 'KeyY'].includes(code)) return
    event.preventDefault()
    if (code === 'Enter') {
      if (!event.repeat) stamp()
    } else historyStep(code === 'KeyY' || event.shiftKey ? 'redo' : 'undo')
  }

  if (view === 'fit')
    return (
      <Rescale
        library={library}
        text={text}
        doc={doc}
        back={() => setView('edit')}
        change={(updated) => {
          change({ text: updated, cursor: { line: 0, word: 0 } }, true)
          setView('edit')
        }}
      />
    )
  if (view === 'preview')
    return (
      <div className="ltPage">
        <LyricSheet doc={doc} />
        <div className="ltRow">
          <Button onClick={() => setView('edit')}>{t('continue')}</Button>
          <Button primary disabled={!!problem || !text.trim()} onClick={apply}>
            {t('publish')}
          </Button>
        </div>
      </div>
    )

  return (
    <div className="ltPage ltEditor" onKeyDown={keys}>
      <div className="ltRow">
        <div className="ltGroup">
          <Choice
            aria-label={t('timingMode')}
            value={mode}
            onChange={(e) => {
              choose(e.target.value)
              move(cursor.line)
            }}
          >
            <option value="line">{t('line')}</option>
            <option value="word">{t('word')}</option>
          </Choice>
          <IconButton
            title={t('undo')}
            icon={Undo2}
            disabled={!history.past.length}
            onClick={() => historyStep('undo')}
          />
          <IconButton
            title={t('redo')}
            icon={Redo2}
            disabled={!history.future.length}
            onClick={() => historyStep('redo')}
          />
          <IconButton
            title={t('rescale')}
            icon={Gauge}
            disabled={!doc.timed.length || !duration}
            onClick={() => setView('fit')}
          />
        </div>
        <Button icon={Eye} disabled={!text.trim() || doc.limited} onClick={() => setView('preview')}>
          {t('preview')}
        </Button>
      </div>
      <small>{t('stampHint')}</small>
      <textarea
        ref={field}
        wrap="off"
        spellCheck={false}
        aria-label={t('enterText')}
        maxLength={maxLyricBytes}
        placeholder={t('inputHint')}
        value={text}
        onClick={(event) => move(text.slice(0, event.target.selectionStart).split('\n').length - 1, false)}
        onKeyUp={(event) => {
          if (['ArrowDown', 'ArrowUp', 'Home', 'End', 'PageUp', 'PageDown'].includes(event.key))
            move(text.slice(0, event.target.selectionStart).split('\n').length - 1, false)
        }}
        onChange={(event) => {
          const value = event.target.value
          const replacing =
            !text ||
            event.nativeEvent.inputType === 'insertFromPaste' ||
            event.nativeEvent.data?.includes('\n') ||
            (value.includes('\n') && !value.startsWith(text.split('\n')[0]))
          const line = replacing ? 0 : value.slice(0, event.target.selectionStart).split('\n').length - 1
          change({ text: value, cursor: { line, word: 0 } })
        }}
      />
      <div className="ltRow">
        <span className="truncate" role="status">
          {target ? t('next', target.line + 1, target.label) : text.trim() ? t('done') : ''}
        </span>
        <Button icon={Crosshair} disabled={!target || player.loading} onClick={stamp}>
          {t('stamp')}
        </Button>
      </div>
      {problem ? (
        <div className="ltRow">
          <button
            className="link"
            role="alert"
            onClick={() => {
              move(problem.line - 1)
              field.current.focus()
            }}
          >
            {problem.code === 'size' ? t('size') : t('issue', problem.line, t(problem.code))}
          </button>
          {problem.code === 'order' && (
            <Button onClick={() => change({ text: serializeLyrics(doc), cursor: { line: 0, word: 0 } }, true)}>
              {t('sort')}
            </Button>
          )}
        </div>
      ) : message ? (
        <small role="status">{message}</small>
      ) : null}
      <div className="ltRow">
        <div className="ltGroup">
          <Button
            disabled={!text.trim() || doc.limited}
            onClick={() => {
              pending.current = text
              draft()
              setMessage(t('draftSaved'))
            }}
          >
            {t('draft')}
          </Button>
          {selected && selected !== text && record.draft?.text && (
            <button
              className="link"
              onClick={() => change({ text: selected, cursor: { line: 0, word: 0 } }, true)}
            >
              {t('replaceDraft')}
            </button>
          )}
        </div>
        <Button primary icon={Check} disabled={!text.trim() || !!problem} onClick={apply}>
          {t('publish')}
        </Button>
      </div>
    </div>
  )
}
