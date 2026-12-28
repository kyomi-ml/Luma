import { useLayoutEffect, useMemo, useRef, useState } from 'react'
import { ArrowLeft, Check, ChevronLeft, ChevronRight, FileUp, ListMusic, Search } from 'lucide-react'
import { Button, IconButton, Modal, Tabs } from './panels'
import { Choice } from './Choice'
import { call, clock } from './player'
import { writer } from './storage.mjs'
import { createPlaylistIndex, importQuery, matchPlaylist } from './playlistMatch.mjs'
import { group, planBatch, resolveBatch, searchCatalog, unmatchedText } from './playlistTransferModel.mjs'
import { documentSource, transferJob } from './playlistWorker.mjs'
import { playlistFileSource, sources } from './playlistSources.mjs'
import { parseYandexPlaylistLink } from './yandexPlaylistLink.mjs'
import { transferText as t } from './playlistTransferText.mjs'
import { PlaylistDuplicate } from './PlaylistDuplicate'

const pageSize = 32
const groups = ['all', 'ready', 'review', 'missing', 'skip']

function Source({ draft, update, read, online }) {
  const file = useRef()
  const { mode, text, service, link } = draft
  const modes = ['file', 'paste', 'link']
  const supported = mode === 'link' && parseYandexPlaylistLink(link)
  const pasted = mode === 'paste' && parseYandexPlaylistLink(text)
  const hint = !supported && !pasted && playlistFileSource(mode === 'link' ? link : mode === 'paste' ? text : '')
  const guide = hint && (
    <Button primary onClick={() => update({ ...draft, mode: 'file', link: '', text: '', service: hint })}>
      {t('file')} · {sources[hint] || t('catalog')}
    </Button>
  )
  return (
    <>
      <div className="ptBar">
        <Tabs
          values={modes.map((key) => t(key))}
          value={t(mode)}
          label={t('inputMode')}
          onChange={(v) => update({ ...draft, mode: modes.find((key) => t(key) === v) })}
        />
        {mode !== 'link' && <small>{t('limits')}</small>}
      </div>
      {mode !== 'link' && <p>{t('inputNote')}</p>}
      {mode === 'link' ? (
        <>
          <label className="ptLink">
            {t('linkLabel')}
            <input
              data-enter
              value={link}
              type="url"
              maxLength={2048}
              spellCheck={false}
              autoComplete="off"
              placeholder="https://music.yandex.ru/users/123/playlists/456"
              onChange={(e) => update({ ...draft, link: e.target.value })}
            />
          </label>
          <small>{t('linkHint')}</small>
          {!supported && <small>{t('linkFallback')}</small>}
          <div className="ptBar ptGuide">
            {guide || <small>{t(online ? 'linkNotice' : 'linkLogin')}</small>}
            {!guide && <Button primary disabled={!online || !supported} onClick={() => read(null, 0, supported)}>
              {t('loadLink')}
            </Button>}
          </div>
        </>
      ) : mode === 'paste' ? (
        <>
          <textarea
            data-enter
            aria-label={t('rawText')}
            spellCheck={false}
            autoComplete="off"
            placeholder={t('example')}
            value={text}
            onChange={(e) => update({ ...draft, text: e.target.value })}
          />
          <div className="ptBar">
            <small>{t('pasteHint')}</small>
            {guide || (pasted ? (
              <Button primary onClick={() => update({ ...draft, mode: 'link', link: pasted.url })}>
                {t('viewLink')}
              </Button>
            ) : (
              <Button primary disabled={!text.trim()} onClick={() => read(text)}>
                {t('preview')}
              </Button>
            ))}
          </div>
        </>
      ) : (
        <div className="ptFile">
          <input
            type="file"
            ref={file}
            hidden
            accept=".csv,.tsv,.txt,.json,.xml,.pls,.wpl,.m3u,.m3u8"
            aria-label={t('choose')}
            onChange={(event) => {
              const selected = event.target.files?.[0]
              event.target.value = ''
              if (selected) read(selected)
            }}
          />
          <Button data-enter primary icon={FileUp} onClick={() => file.current.click()}>
            {t('choose')}
          </Button>
          <small>{t('fileTypes')}</small>
        </div>
      )}
      {mode !== 'link' && (
        <div className="ptGuide">
          <div className="ptBar">
            <strong>{t('help')}</strong>
            <Choice
              aria-label={t('service')}
              value={service}
              onChange={(e) => update({ ...draft, service: e.target.value })}
            >
              {Object.entries(sources).map(([id, label]) => (
                <option key={id} value={id}>
                  {label || t(id === 'generic' ? 'others' : 'catalog')}
                </option>
              ))}
            </Choice>
          </div>
          <small aria-live="polite">{t(service)}</small>
        </div>
      )}
    </>
  )
}

function PlaylistPicker({ preview, read }) {
  const { playlists, playlistIndex, source } = preview
  if (!playlists) return null
  const many = playlists.length > 100
  return (
    <label>
      {t('chooseList')}
      {many ? (
        <input
          aria-label={t('listNumber')}
          type="number"
          min="1"
          max={playlists.length}
          defaultValue={playlistIndex + 1}
          title={t('count', playlistIndex + 1, playlists.length)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') e.target.blur()
          }}
          onBlur={(e) => {
            const i = e.target.valueAsNumber - 1
            if (e.target.validity.valid && Number.isInteger(i) && i !== playlistIndex) read(source, i)
            else e.target.value = playlistIndex + 1
          }}
        />
      ) : (
        <Choice value={playlistIndex} onChange={(e) => read(source, Number(e.target.value))}>
          {playlists.map((name, i) => (
            <option key={i} value={i}>
              {i + 1}. {name}
            </option>
          ))}
        </Choice>
      )}
    </label>
  )
}

function detail(track) {
  const duration = track.seconds || track.duration
  return [track.version, track.artist, track.album, duration && clock(duration)].filter(Boolean).join(' · ')
}

function Origin({ row }) {
  const info = detail(row)
  return (
    <span className="ptNames" title={[row.title, info].filter(Boolean).join(' · ')}>
      <strong dir="auto">{row.title || t('idOnly')}</strong>
      {info && <small dir="auto">{info}</small>}
    </span>
  )
}

function Selection({ row, track }) {
  if (row.title !== track.title || row.artist !== track.artist) return <Origin row={track} />
  const info = detail({ ...track, artist: '' })
  return (
    <span className="ptNames" title={info}>
      <strong>{t(track.file ? 'local' : 'catalog')}</strong>
      {info && <small dir="auto">{info}</small>}
    </span>
  )
}

function Review({
  preview,
  read,
  title,
  setTitle,
  browse,
  setBrowse,
  reset,
  edit,
  copy,
  online,
  confirm,
  save,
}) {
  const { entries, skipped } = preview
  const { filter, page, last, offset } = browse
  const { counts, visible, batch } = useMemo(() => {
    const counts = { all: entries.length, ready: 0, review: 0, missing: 0, skip: 0 }
    const visible = []
    entries.forEach((entry, i) => {
      const status = group(entry)
      counts[status]++
      if (filter === 'all' || filter === status) visible.push(i)
    })
    return { counts, visible, batch: online ? planBatch(entries) : null }
  }, [entries, filter, online])
  const pages = Math.ceil(visible.length / pageSize)
  const current = Math.max(0, Math.min(pages - 1, page))
  const list = useRef()
  useLayoutEffect(() => {
    list.current.scrollTop = offset
  }, [current, filter, offset])
  const change = (filter, page) => setBrowse({ filter, page, offset: 0 })
  const remember = () => setBrowse({ ...browse, offset: list.current.scrollTop })
  const ready = counts.ready

  return (
    <>
      <div className="ptLabels">
        <PlaylistPicker preview={preview} read={read} />
        <label>
          {t('listName')}
          <input value={title} autoComplete="off" maxLength={150} onChange={(e) => setTitle(e.target.value)} />
        </label>
      </div>
      <div className="ptBar">
        <Choice
          data-enter={last == null || undefined}
          aria-label={t('filter')}
          value={filter}
          onChange={(e) => change(e.target.value, 0)}
        >
          {groups.map((v) => (
            <option key={v} value={v}>
              {t(v)} · {counts[v]}
            </option>
          ))}
        </Choice>
        <div className="ptTools">
          {counts.missing + counts.review > 0 && (
            <Button
              icon={ListMusic}
              onClick={() => {
                remember()
                copy()
              }}
            >
              {t('copy')}
            </Button>
          )}
          {!!batch?.groups.length && (
            <Button
              icon={Search}
              onClick={() => {
                remember()
                confirm(batch.groups)
              }}
            >
              {t(batch.label)}
            </Button>
          )}
        </div>
      </div>
      <div ref={list} className="ptRows" aria-label={t('heading')} role="group">
        {!visible.length && <p>{t(entries.length ? 'emptyFilter' : 'IMPORT_EMPTY')}</p>}
        {visible.slice(current * pageSize, (current + 1) * pageSize).map((i) => {
          const entry = entries[i]
          const { row, track, excluded, candidates, failed } = entry
          const action = excluded
            ? 'excluded'
            : failed
              ? 'lookupFailed'
              : candidates.length
                ? 'pickMatch'
                : 'chooseManually'
          const selected = track && !excluded
          return (
            <button
              key={i}
              type="button"
              className="ptRow"
              data-status={group(entry)}
              data-enter={last === i || undefined}
              onClick={() => {
                setBrowse({ ...browse, last: i, offset: list.current.scrollTop })
                edit(i)
              }}
            >
              <small>{i + 1}</small>
              <Origin row={row} />
              {selected ? (
                <span className="ptSelection">
                  <Check aria-label={t('ready')} />
                  <Selection row={row} track={track} />
                </span>
              ) : (
                <span className="ptSelection">{t(action)}</span>
              )}
              <ChevronRight aria-hidden="true" />
            </button>
          )
        })}
      </div>
      <div className="ptBar">
        <small>{online ? t('onlineHint') : t('localOnly')}</small>
        {pages > 1 && (
          <div className="ptTools">
            <IconButton
              title={t('previous')}
              icon={ChevronLeft}
              disabled={!current}
              onClick={() => change(filter, current - 1)}
            />
            <small role="status">{t('count', current + 1, pages)}</small>
            <IconButton
              title={t('next')}
              icon={ChevronRight}
              disabled={current === pages - 1}
              onClick={() => change(filter, current + 1)}
            />
          </div>
        )}
      </div>
      <div className="ptFoot">
        <p>
          {ready ? t('willSave', ready, entries.length) : t('noSelection')}{' '}
          {skipped > 0 && t('unsaved', skipped)}
        </p>
        <div className="ptBar">
          <Button icon={ArrowLeft} onClick={reset}>
            {t('changeSource')}
          </Button>
          <Button primary disabled={!ready || !title.trim()} onClick={save}>
            {t('save')}
          </Button>
        </div>
      </div>
    </>
  )
}

function Resolve({ preview, editor, setEditor, change, online, confirm, back }) {
  const { index, text, matches, remote } = editor
  const entry = preview.entries[index]
  const safe = importQuery({ title: text, artist: '' })
  const lookup = (event) => {
    event.preventDefault()
    if (text.trim()) setEditor({ ...editor, matches: preview.index.search(text), remote: false })
  }
  return (
    <>
      <div className="ptBar">
        <small>{t('sourceRow', index + 1)}</small>
        <Origin row={entry.row} />
      </div>
      <small>{entry.row.title ? t('manualHint') : t('idHint')}</small>
      <form className="ptFind" onSubmit={lookup}>
        <input
          data-enter
          type="search"
          maxLength={250}
          aria-label={t('searchHint')}
          spellCheck={false}
          autoComplete="off"
          value={text}
          placeholder={t('searchHint')}
          onChange={(e) => setEditor({ ...editor, text: e.target.value })}
        />
        <Button icon={Search} type="submit" disabled={!text.trim()}>
          {t('search')}
        </Button>
        {online && (
          <Button type="button" disabled={!safe} onClick={() => confirm([{ query: safe }])}>
            {t('online')}
          </Button>
        )}
      </form>
      <small>{t(online ? (!safe && text.trim() ? 'blockedQuery' : 'onlineHint') : 'localOnly')}</small>
      <div className="ptBar">
        <strong>{t('searchResults', index + 1)}</strong>
        <small>{t(remote ? 'catalog' : 'library')}</small>
      </div>
      <div className="ptRows">
        {!matches.length && <p>{t('noHit')}</p>}
        {matches.map((track, i) => (
          <button
            key={i}
            className="ptRow ptCandidate"
            type="button"
            onClick={() => change({ track, excluded: false, failed: false })}
          >
            <Origin row={track} />
            {entry.track?.id === track.id && <Check aria-label={t('ready')} />}
            <small>{t(track.file ? 'local' : 'catalog')}</small>
            <ChevronRight aria-hidden="true" />
          </button>
        ))}
      </div>
      <div className="ptBar">
        <Button icon={ArrowLeft} onClick={back}>
          {t('back')}
        </Button>
        <Button onClick={() => change({ excluded: !entry.excluded })}>
          {t(entry.excluded ? 'restore' : 'omit')}
        </Button>
      </div>
    </>
  )
}

function Consent({ requests, send, back }) {
  return (
    <>
      <h3>{t('consent')}</h3>
      <p>{t('sendNote')}</p>
      <small>{t('batch', requests.length)}</small>
      <ol className="ptRows ptQueries" tabIndex={0}>
        {requests.map(({ query }) => (
          <li key={query} dir="auto">
            {query}
          </li>
        ))}
      </ol>
      <small>{t('stopNote')}</small>
      <div className="ptBar">
        <Button data-enter icon={ArrowLeft} onClick={back}>
          {t('back')}
        </Button>
        <Button primary onClick={send}>
          {t('submit')}
        </Button>
      </div>
    </>
  )
}

function Unmatched({ entries, back }) {
  const text = useMemo(() => unmatchedText(entries, t('noText')), [entries])
  return (
    <>
      <h3>{t('copy')}</h3>
      <small>{t('copyHint')}</small>
      <textarea
        data-enter
        aria-label={t('copy')}
        readOnly
        spellCheck={false}
        value={text}
        onFocus={(event) => event.target.select()}
      />
      <div className="ptBar">
        <Button icon={ArrowLeft} onClick={back}>
          {t('back')}
        </Button>
      </div>
    </>
  )
}

function Progress({ busy, cancel }) {
  const { step, done, total } = busy
  return (
    <div className="ptProgress">
      <strong role="status">
        {t(step)} {total > 0 && t('count', done, total)}
      </strong>
      <progress max={total || 1} value={total ? done : undefined} aria-label={t(step)} />
      {step === 'searching' && <small>{t('stopNote')}</small>}
      {step !== 'saving' && (
        <Button data-enter onClick={cancel}>
          {t('cancel')}
        </Button>
      )}
    </div>
  )
}

const firstPage = { filter: 'all', page: 0, offset: 0 }

export default function PlaylistTransfer({ catalog, account, initialLink, initialService, saveList, notice, close }) {
  const online = !!account?.uid && !account.offline
  const root = useRef()
  const active = useRef(null)
  const sequence = useRef(0)
  const [draft, update] = useState({
    mode: initialLink ? 'link' : 'file',
    link: initialLink,
    text: '',
    service: initialService || 'spotify',
  })
  const [preview, setPreview] = useState(null)
  const [title, setTitle] = useState('')
  const [browse, setBrowse] = useState(firstPage)
  const [editor, setEditor] = useState(null)
  const [copying, copy] = useState(false)
  const [requests, confirm] = useState(null)
  const [busy, setBusy] = useState(null)
  const [error, fail] = useState('')
  const [note, report] = useState('')
  const [duplicate, setDuplicate] = useState(false)
  const step = busy
    ? 'busy'
    : requests
      ? 'consent'
      : copying
        ? 'copy'
        : editor
          ? 'resolve'
          : duplicate
            ? 'duplicate'
            : preview
              ? 'review'
              : 'source'

  useLayoutEffect(() => () => active.current?.abort(), [])
  useLayoutEffect(() => {
    if (online) return
    confirm(null)
    if (busy?.step === 'searching' || busy?.step === 'fetching') stop()
  }, [online])
  useLayoutEffect(() => {
    if (root.current.contains(document.activeElement)) return
    const target =
      root.current.querySelector('[data-enter]') ||
      root.current.querySelector('select, input:not([hidden]), button')
    target?.focus({ preventScroll: true })
  }, [step, draft.mode])

  function stop() {
    if (busy?.step === 'saving') return
    active.current?.abort()
    active.current = null
    if (busy?.step === 'searching') report(t('cancelled'))
    setBusy(null)
  }
  function back() {
    fail('')
    report('')
    if (active.current) stop()
    else if (requests) confirm(null)
    else if (editor) setEditor(null)
    else if (copying) copy(false)
    else if (duplicate) setDuplicate(false)
    else close()
  }

  async function run(step, operation) {
    if (active.current) return
    const controller = new AbortController()
    const { signal } = controller
    active.current = controller
    setBusy({ step })
    fail('')
    report('')
    const progress = (stage) => (done, total) => {
      if (!signal.aborted) setBusy({ step: stage, done, total })
    }
    try {
      await operation(signal, progress)
    } catch (error) {
      if (signal.aborted) return
      if (step === 'saving') fail(t('saveFailed'))
      else if (step === 'searching') fail(t('failed'))
      else if (step === 'fetching' && error !== 'IMPORT_TOO_MANY_ROWS') fail(t('LINK_UNAVAILABLE'))
      else fail(t(typeof error === 'string' && /^IMPORT_[A-Z_]+$/.test(error) ? error : 'IMPORT_INVALID'))
    } finally {
      if (active.current === controller) {
        active.current = null
        setBusy(null)
      }
    }
  }

  function read(source, playlistIndex = 0, link) {
    if (link && !online) return
    run(link ? 'fetching' : 'opening', async (signal, progress) => {
      const linked = link ? await call('playlist', link.id, link.uid) : null
      signal.throwIfAborted()
      const { rows, title, playlists, skipped } = await transferJob(
        { source: link ? documentSource(linked) : source, playlistIndex, linked: !!link },
        signal,
      )
      signal.throwIfAborted()
      const index =
        preview?.catalog === catalog
          ? preview.index
          : await createPlaylistIndex(catalog, { signal, onProgress: progress('indexing') })
      const results = await matchPlaylist(index, rows, { signal, onProgress: progress('matching') })
      signal.throwIfAborted()
      const entries = results.map((match, i) => {
        const row = rows[i]
        const original = linked?.tracks[row.position]
        if (!original?.id || original.unavailable) return { row, ...match }
        return {
          row,
          track: match.track?.file ? match.track : original,
          candidates: [original, ...match.candidates.filter((track) => track.id !== original.id)],
        }
      })
      setPreview({ catalog, index, entries, playlists, source, playlistIndex, skipped })
      setBrowse(firstPage)
      setTitle(
        ((typeof source === 'string' && title === 'playlist') || !title ? t('newList') : title).slice(0, 150),
      )
    })
  }
  function edit(index) {
    report('')
    fail('')
    const { row, candidates, track } = preview.entries[index]
    const matches = track && !candidates.includes(track) ? [track, ...candidates] : candidates
    setEditor({ index, text: row.query || '', matches, remote: false })
  }
  function change(patch) {
    const entries = preview.entries.slice()
    entries[editor.index] = { ...entries[editor.index], ...patch }
    setPreview({ ...preview, entries })
    back()
  }
  function send() {
    if (!online || !requests?.length) return
    confirm(null)
    run('searching', async (signal, progress) => {
      let { entries } = preview
      let errors = 0
      let matched = 0
      const status = progress('searching')
      status(0, requests.length)
      for (const [i, { query, indices }] of requests.entries()) {
        const tracks = await searchCatalog(call, query, signal)
        signal.throwIfAborted()
        if (editor) {
          if (tracks) setEditor({ ...editor, matches: tracks, remote: true })
          else fail(t('failed'))
          return
        }
        entries = await resolveBatch(entries, indices, tracks, ++sequence.current, signal)
        signal.throwIfAborted()
        if (!tracks) errors++
        for (const index of indices) if (entries[index].track) matched++
        setPreview({ ...preview, entries })
        status(i + 1, requests.length)
      }
      report(t('result', matched, errors))
    })
  }
  function save() {
    const tracks = preview.entries.filter((item) => group(item) === 'ready').map((item) => item.track)
    const name = title.trim()
    if (!tracks.length || !name) return
    run('saving', async (signal) => {
      await writer.flush()
      signal.throwIfAborted()
      const saved = await saveList(name, tracks, { copy: duplicate })
      signal.throwIfAborted()
      if (saved?.duplicate) return setDuplicate(true)
      notice(t('added', name, tracks.length))
      close()
    })
  }

  return (
    <Modal title={t('transfer')} close={back} wide>
      <div className="playlistTransfer" data-step={step} ref={root}>
        {step === 'busy' && <Progress busy={busy} cancel={stop} />}
        {step === 'source' && (
          <Source
            {...{ draft, online, read }}
            update={(next) => {
              fail('')
              update(next)
            }}
          />
        )}
        {step === 'review' && (
          <Review
            {...{ preview, read, title, setTitle, browse, setBrowse, edit, online, confirm, save }}
            copy={() => {
              report('')
              fail('')
              copy(true)
            }}
            reset={() => {
              report('')
              fail('')
              setPreview(null)
            }}
          />
        )}
        {step === 'resolve' && <Resolve {...{ preview, editor, setEditor, change, online, confirm, back }} />}
        {step === 'duplicate' && (
          <PlaylistDuplicate
            title={title.trim()}
            count={preview.entries.filter((item) => group(item) === 'ready').length}
            keep={close}
            copy={save}
            back={back}
          />
        )}
        {step === 'copy' && <Unmatched entries={preview.entries} back={back} />}
        {step === 'consent' && <Consent {...{ requests, send, back }} />}
        {error && <small role="alert">{error}</small>}
        {note && <small role="status">{note}</small>}
      </div>
    </Modal>
  )
}
