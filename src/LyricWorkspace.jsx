import { useContext, useEffect, useMemo, useRef, useState } from 'react'
import { BookmarkPlus, FileDown, FileUp, Minus, Pause, Play, Plus, Trash2 } from 'lucide-react'
import { Button, IconButton, Modal, Switch, Tabs } from './panels'
import { Choice } from './Choice'
import { call, clock } from './player'
import { LyricsContext, useLyricDocument, useLyricMoment } from './lyricLibrary'
import { lyricText as t } from './lyricText.mjs'
import {
  decodeChapters,
  lrcTime,
  lyricBytes,
  lyricDocument,
  maxLyricBytes,
  readLyricBytes,
  serializeLyrics,
} from './lyricTiming.mjs'
import LyricEditor from './LyricEditor'

function Transport({ library, editing }) {
  const { player, duration, jump } = library
  return (
    <div className="ltTransport">
      <IconButton
        title={t(player.playing ? 'pause' : 'play')}
        icon={player.playing ? Pause : Play}
        disabled={player.loading}
        onClick={() => (player.active ? player.toggle() : jump(0))}
      />
      <small>{clock(player.elapsed)}</small>
      <input
        type="range"
        min="0"
        max={duration || 1}
        step="0.01"
        disabled={!duration || player.loading}
        aria-label={t('navigation')}
        value={player.elapsed}
        onChange={(e) => jump(e.target.valueAsNumber)}
      />
      <small>{clock(duration)}</small>
      {editing && (
        <Button
          disabled={!!player.direct || !player.active || player.loading}
          title={player.direct ? t('directHint') : undefined}
          aria-pressed={player.previewActive}
          onClick={() => player.previewRate(player.previewActive ? null : 0.75)}
        >
          {t(player.previewActive ? 'resetSpeed' : 'slow')}
        </Button>
      )}
    </div>
  )
}

function TextPanel({ library, pending }) {
  const { record, edit, source, sources, local, shift } = library
  const { doc, text } = useLyricDocument(library)
  const { row } = useLyricMoment(doc, library.player)
  const input = useRef()
  const [picked, pick] = useState(null)
  const [format, select] = useState('enhanced')
  const [error, fail] = useState('')
  const [message, setMessage] = useState('')
  const [busy, working] = useState(false)
  const allowed = local || source === 'embedded'
  useEffect(
    () => () => {
      pending.current = false
    },
    [pending],
  )
  function adjust(value) {
    edit({ offsets: { ...record.offsets, [source]: value } })
  }
  async function load(file) {
    if (!file || pending.current) return
    fail('')
    setMessage('')
    pending.current = true
    working(true)
    try {
      if (file.size > maxLyricBytes) throw new Error('size')
      const data = readLyricBytes(await file.arrayBuffer())
      const preview = lyricDocument(data)
      if (preview.limited) throw new Error('size')
      if (!preview.rows.length) throw new Error('empty')
      pick({ text: data, preview })
    } catch (e) {
      fail(t(e.message))
    } finally {
      pending.current = false
      working(false)
    }
  }
  async function exportFile(value) {
    if (pending.current) return
    fail('')
    setMessage('')
    if (lyricBytes(value) > maxLyricBytes) return fail(t('size'))
    pending.current = true
    working(true)
    try {
      if (await call('saveDocument', { kind: 'lyrics', text: value })) setMessage(t('exported'))
    } catch {
      fail(t('exportError'))
    } finally {
      pending.current = false
      working(false)
    }
  }
  function apply() {
    edit({
      source: 'imported',
      imported: { text: picked.text },
      offsets: { ...record.offsets, imported: 0 },
      showCaption: false,
    })
    pick(null)
    fail('')
    setMessage('')
  }
  return (
    <div className="ltPage">
      {picked ? (
        <>
          <strong>{t('importedInfo', picked.preview.rows.length, picked.preview.wordCount)}</strong>
          <pre className="ltSample">
            {picked.preview.rows
              .slice(0, 5)
              .map((row) => row.text)
              .join('\n')}
          </pre>
          {record.imported?.text && (
            <>
              <small>{t('replacement')}</small>
              <div className="ltRow">
                <Button icon={FileDown} disabled={busy} onClick={() => exportFile(record.imported.text)}>
                  {t('saveCopy')}
                </Button>
              </div>
            </>
          )}
          <div className="ltRow">
            <Button
              disabled={busy}
              onClick={() => {
                pick(null)
                fail('')
                setMessage('')
              }}
            >
              {t('cancel')}
            </Button>
            <Button primary disabled={busy} onClick={apply}>
              {t(record.imported?.text ? 'replace' : 'confirmImport')}
            </Button>
          </div>
        </>
      ) : (
        <>
          <div className="ltRow">
            <label>
              {t('source')}
              <Choice
                value={source}
                disabled={busy}
                onChange={(e) => {
                  edit({ source: e.target.value })
                  fail('')
                  setMessage('')
                }}
              >
                {sources.map((key) => (
                  <option key={key} value={key}>
                    {t(key)}
                  </option>
                ))}
              </Choice>
            </label>
            <input
              ref={input}
              hidden
              type="file"
              aria-label={t('fileLabel')}
              accept=".lrc,.txt"
              onChange={(e) => {
                const file = e.target.files?.[0]
                e.target.value = ''
                load(file)
              }}
            />
            <Button icon={FileUp} disabled={busy} onClick={() => input.current.click()}>
              {t('opening')}
            </Button>
          </div>
          <small>{t('fileHelp')}</small>
          {!allowed && (
            <>
              <div className="ltRow">
                <Button disabled={busy || text == null} onClick={() => library.cacheAction('refresh')}>
                  {t('refresh')}
                </Button>
                <Button disabled={busy || !text} onClick={() => library.cacheAction('remove')}>
                  {t('forget')}
                </Button>
              </div>
              <small>{t(library.requests.get(library.cacheKey)?.removed ? 'cacheRemoved' : 'cacheHint')}</small>
            </>
          )}
          {!!doc.timed.length && (
            <>
              <div className="ltPreview" dir="auto">
                {row?.text || doc.timed[0].text}
              </div>
              <div className="ltRow">
                <strong>{t('shift')}</strong>
                <div className="ltGroup">
                  <IconButton
                    icon={Minus}
                    title={t('earlier')}
                    disabled={shift <= -120000}
                    onClick={() => adjust(shift - 250)}
                  />
                  <output>{t('ms', shift > 0 ? '+' + shift : shift)}</output>
                  <IconButton
                    icon={Plus}
                    title={t('later')}
                    disabled={shift >= 120000}
                    onClick={() => adjust(shift + 250)}
                  />
                  <Button disabled={!shift} onClick={() => adjust(0)}>
                    {t('reset')}
                  </Button>
                </div>
              </div>
              <small>{t('adjustmentHint')}</small>
            </>
          )}
          {library.privateTrack ? (
            <small>{t('privateCaption')}</small>
          ) : (
            local && (
              <Switch
                label={t('allowCaption')}
                value={record.showCaption === source}
                onChange={(show) => edit({ showCaption: show ? source : false })}
              />
            )
          )}
          {allowed && text && !doc.limited ? (
            <div className="ltRow">
              <Choice
                aria-label={t('exportFormat')}
                value={doc.wordCount ? format : 'ordinary'}
                disabled={busy || !doc.wordCount}
                onChange={(e) => select(e.target.value)}
              >
                <option value="ordinary">LRC · {t('ordinary')}</option>
                <option value="enhanced">Enhanced LRC · {t('enhanced')}</option>
              </Choice>
              <Button
                icon={FileDown}
                disabled={busy}
                onClick={() => exportFile(serializeLyrics(doc, format === 'enhanced'))}
              >
                {t('export')}
              </Button>
            </div>
          ) : (
            !allowed && <small>{t('noExport')}</small>
          )}
        </>
      )}
      {error && <small role="alert">{error}</small>}
      {message && <small role="status">{message}</small>}
    </div>
  )
}

function MarkerPanel({ library }) {
  const { chapters, notes, timeline, player, annotate, jump, duration } = library
  const [comment, input] = useState('')
  const [removed, store] = useState(null)
  const [custom, setCustom] = useState(null)
  const source = custom !== null ? custom : ''
  const parsed = useMemo(() => decodeChapters(source, duration), [source, duration])
  const invalid = source.split(/\r?\n/).filter((line) => line.trim()).length !== parsed.length
  function save(changes) {
    annotate({ notes: changes.length ? changes.slice().sort((a, b) => a.time - b.time) : null })
  }
  function add(event) {
    event.preventDefault()
    if (notes.length >= 500 || player.loading) return
    const time = Math.round(player.playbackTime() * 1000) / 1000
    if (!Number.isFinite(time) || time < 0) return
    save([...notes, { time, text: comment.trim() || t('noteDefault'), id: crypto.randomUUID() }])
    input('')
  }
  if (custom !== null)
    return (
      <div className="ltPage">
        <strong>{t('chapterInput')}</strong>
        <small>{t('chapterHelp')}</small>
        <textarea
          aria-label={t('chapterInput')}
          autoFocus
          value={custom}
          placeholder={t('chapterHint')}
          maxLength={65536}
          onChange={(e) => setCustom(e.target.value)}
        />
        {invalid && <small role="alert">{t('chapterInvalid')}</small>}
        <div className="ltRow">
          <Button onClick={() => setCustom(null)}>{t('cancel')}</Button>
          {timeline.chapters != null && (
            <Button
              onClick={() => {
                annotate({ chapters: null })
                setCustom(null)
              }}
            >
              {t('autoChapters')}
            </Button>
          )}
          <Button
            primary
            disabled={invalid}
            onClick={() => {
              annotate({ chapters: custom })
              setCustom(null)
            }}
          >
            {t('chapterSave')}
          </Button>
        </div>
      </div>
    )
  return (
    <div className="ltPage">
      <form className="ltRow" onSubmit={add}>
        <input
          type="text"
          aria-label={t('note')}
          autoComplete="off"
          maxLength={180}
          value={comment}
          onChange={(e) => input(e.target.value)}
          placeholder={t('noteDefault')}
        />
        <Button icon={BookmarkPlus} type="submit" primary disabled={notes.length >= 500 || player.loading}>
          {t('addNote')}
        </Button>
      </form>
      <small>{t('noteHint')}</small>
      {notes.length >= 500 && <small>{t('noteLimit')}</small>}
      <div className="ltRow">
        <strong>
          {t('chapters')} · {chapters.length}
        </strong>
        <Button
          onClick={() =>
            setCustom(
              timeline.chapters ?? chapters.map((item) => lrcTime(item.time) + ' ' + item.title).join('\n'),
            )
          }
        >
          {t('chapterEdit')}
        </Button>
      </div>
      <div className="ltMarkers">
        {chapters.map((item) => (
          <button key={item.time} className="ltJump" onClick={() => jump(item.time)}>
            <small>{clock(item.time)}</small>
            <span dir="auto">{item.title}</span>
          </button>
        ))}
        <strong>
          {t('notes')} · {notes.length}
        </strong>
        {!notes.length && <small>{t('noNotes')}</small>}
        {notes.map((item) => (
          <div key={item.id} className="ltRow">
            <button className="ltJump" onClick={() => jump(item.time)}>
              <small>{lrcTime(item.time)}</small>
              <span dir="auto">{item.text}</span>
            </button>
            <IconButton
              title={t('remove')}
              icon={Trash2}
              onClick={() => {
                store(item)
                save(notes.filter((note) => note.id !== item.id))
              }}
            />
          </div>
        ))}
      </div>
      {removed && (
        <div className="ltRow">
          <Button
            disabled={notes.length >= 500}
            onClick={() => {
              save([...notes, removed])
              store(null)
            }}
          >
            {t('restore')}
          </Button>
        </div>
      )}
    </div>
  )
}

const modes = ['text', 'editor', 'markers']
export default function LyricWorkspace({ initial, close }) {
  const library = useContext(LyricsContext)
  const [mode, show] = useState(initial)
  const pending = useRef(false)
  const editing = mode === 'editor'
  useEffect(() => {
    if (editing) return () => library.player.previewRate(null)
  }, [editing])
  return (
    <Modal
      title={t('tools')}
      close={() => {
        if (!pending.current) close()
      }}
      wide
    >
      <section className="lyricWorkspace">
        <div className="ltRow ltTop">
          <Tabs
            label={t('tools')}
            values={modes.map((key) => t(key))}
            value={t(mode)}
            onChange={(value) => {
              if (!pending.current) show(modes.find((key) => t(key) === value))
            }}
          />
          <strong className="truncate" dir="auto">
            {library.track?.title}
          </strong>
        </div>
        {mode === 'text' && <TextPanel {...{ library, pending }} />}
        {mode === 'editor' && <LyricEditor library={library} finish={() => show('text')} />}
        {mode === 'markers' && <MarkerPanel library={library} />}
        <Transport {...{ library, editing }} />
      </section>
    </Modal>
  )
}
