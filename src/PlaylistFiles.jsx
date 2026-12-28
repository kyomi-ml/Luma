import { Choice } from './Choice'
import { tr } from './uiText.mjs'
import { lazy, Suspense, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { FileInput, FileOutput, ListMusic } from 'lucide-react'
import { Button, Modal } from './panels'
import { call } from './player'
import { writer } from './storage.mjs'
import { transferText as text } from './playlistTransferText.mjs'
import { PlaylistDuplicate } from './PlaylistDuplicate'
import { documentSource, transferJob } from './playlistWorker.mjs'
import './playlist-transfer.css'

const PlaylistTransfer = lazy(() => import('./PlaylistTransfer'))
const fileMap = (files) => new Map(files.filter((t) => t.file).map((t) => [t.file, t]))
const countMessage = (added, total) =>
  added + tr(' из ') + total + (added < total ? tr(' · пропущено ') + (total - added) : '')

export function PlaylistFiles({ files, lists, saveList, notice, catalog, account, transferRequest, onTransferOpen }) {
  const [dialog, open] = useState(false)
  const [transfer, showTransfer] = useState(false)
  const [duplicate, setDuplicate] = useState(null)
  const [report, setReport] = useState(null)
  const [selected, select] = useState('')
  const [format, choose] = useState('m3u8')
  const [busy, setBusy] = useState(false)
  const [error, fail] = useState('')
  const pending = useRef(null)
  const available = useRef(files)
  const list = lists.find((item) => item.id === selected) || lists[0]
  const portable = format === 'playlist-json' || format === 'playlist-csv'
  const preview = report?.list === list && report?.format === format ? report : null

  useLayoutEffect(() => {
    available.current = files
  }, [files])
  // The native picker may finish after a tab change or sign-out. Ignore the
  // late response before it can create a playlist in a detached session.
  useLayoutEffect(() => () => { pending.current = null }, [])

  useEffect(() => {
    if (!transferRequest || busy || dialog || duplicate) return
    showTransfer(transferRequest)
    onTransferOpen?.()
  }, [transferRequest, busy, dialog, duplicate, onTransferOpen])

  useEffect(() => {
    setReport(null)
    if (!dialog || !portable || !list) return
    const controller = new AbortController()
    const { signal } = controller
    async function prepare() {
      try {
        const result = await transferJob({ source: documentSource(list), format }, signal)
        if (!signal.aborted) setReport({ list, format, ...result })
      } catch (reason) {
        if (!signal.aborted) setReport({ list, format, error: text(typeof reason === 'string' ? reason : 'IMPORT_INVALID') })
      }
    }
    prepare()
    return () => controller.abort()
  }, [dialog, list, portable, format])

  function dismissDuplicate() {
    if (pending.current) return
    setDuplicate(null)
    fail('')
  }

  async function perform(exporting, copy = null) {
    if (pending.current || (exporting && portable && !preview?.text)) return
    const operation = {}
    pending.current = operation
    setBusy(true)
    fail('')
    try {
      await writer.flush()
      if (pending.current !== operation) return
      if (exporting && portable) {
        const saved = await call('saveDocument', { kind: format, text: preview.text })
        if (saved && pending.current === operation) {
          open(false)
          notice(tr('Сохранено ') + countMessage(preview.count, list.tracks.length))
        }
        return
      }
      if (exporting) {
        const known = fileMap(available.current)
        const keys = list.tracks.map((t) => t.file).filter((key) => known.has(key))
        if (!keys.length) return fail(tr("В плейлисте нет записей из раздела «Мои файлы»."))
        const result = await call('playlistExport', { format, keys })
        if (!result || pending.current !== operation) return
        open(false)
        notice(tr('Сохранено ') + countMessage(result.count, list.tracks.length))
      } else {
        const result = copy || await call('playlistImport')
        if (!result || pending.current !== operation) return
        const known = fileMap(available.current)
        const rows = result.keys.map((key) => known.get(key)).filter(Boolean)
        if (copy && rows.length !== copy.keys.length) return fail(text('changedFiles'))
        if (!rows.length)
          return fail(tr("Совпадений нет. Добавьте исходные записи в «Мои файлы» и повторите импорт."))
        const saved = await saveList(result.title, rows, { copy: !!copy })
        if (pending.current !== operation) return
        if (saved?.duplicate) return setDuplicate({
          title: result.title,
          keys: rows.map(track => track.file),
          skipped: result.keys.length + result.skipped - rows.length,
        })
        setDuplicate(null)
        notice(
          tr('Добавлено в «') +
            result.title +
            tr('» · ') +
            countMessage(rows.length, result.keys.length + result.skipped),
        )
      }
    } catch (e) {
      if (pending.current === operation)
        fail(exporting && portable ? text('saveFailed') : e?.message || text('saveFailed'))
    } finally {
      if (pending.current === operation) {
        pending.current = null
        setBusy(false)
      }
    }
  }

  return (
    <>
      <div className="hrow actions">
        <Button icon={FileInput} disabled={busy} onClick={() => perform(false)}>{tr("Импорт плейлиста")}</Button>
        <Button icon={ListMusic} disabled={busy} onClick={() => showTransfer(true)}>{text('fromApps')}</Button>
        <Button
          icon={FileOutput}
          disabled={busy || !lists.length}
          onClick={() => {
            fail('')
            open(true)
          }}
        >{tr("Экспорт плейлиста")}</Button>
      </div>
      {transfer && (
        <Suspense fallback={<p role="status">{tr("Загрузка…")}</p>}>
          <PlaylistTransfer
            key={account?.uid || 'local'}
            initialService={transfer.fileSource}
            initialLink={typeof transfer === 'string' ? transfer : ''}
            catalog={catalog || files}
            lists={lists}
            account={account}
            saveList={saveList}
            notice={notice}
            close={() => showTransfer(false)}
          />
        </Suspense>
      )}
      {duplicate && (
        <Modal title={tr("Импорт плейлиста")} close={dismissDuplicate}>
          <PlaylistDuplicate
            title={duplicate.title}
            count={duplicate.keys.length}
            keep={dismissDuplicate}
            copy={() => perform(false, duplicate)}
            busy={busy}
          />
          {error && <p role="alert">{error}</p>}
        </Modal>
      )}
      {!dialog && !duplicate &&
        (error ? (
          <p role="alert">{tr(error)}</p>
        ) : (
          <p className="muted" role="status">
            {busy
              ? tr("Читаем плейлист…")
              : tr("M3U, M3U8 и XSPF · Только записи из «Моих файлов». Ссылки на музыку из сети пропускаются.")}
          </p>
        ))}
      {dialog && (
        <Modal
          title={tr("Экспорт плейлиста")}
          close={() => {
            if (!pending.current) {
              fail('')
              open(false)
            }
          }}
        >
          <div className="playlistDocument">
          <label className="field">{tr("Плейлист")}<Choice
              value={list?.id || ''}
              disabled={busy}
              onChange={(e) => {
                select(e.target.value)
                fail('')
              }}
            >
              {lists.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.folder ? item.folder + ' / ' : ''}
                  {item.title} · {item.tracks.length}
                </option>
              ))}
            </Choice>
          </label>
          <label className="field">{tr("Формат")}<Choice value={format} disabled={busy} onChange={(e) => { fail(''); choose(e.target.value) }}>
              <option value="m3u8">M3U8 · UTF-8</option>
              <option value="m3u">M3U · UTF-8</option>
              <option value="xspf">XSPF</option>
              <option value="playlist-json">JSON · {text('portable')}</option>
              <option value="playlist-csv">CSV · {text('portable')}</option>
            </Choice>
          </label>
          {portable ? <>
            <p>{text('exportNote')}</p>
            {!preview ? <p role="status">{text('preparing')}</p> : preview.error
              ? <p role="alert">{preview.error}</p>
              : <div role="status">
                <strong>{text('exportReport', preview.count, list.tracks.length, Math.ceil(preview.bytes / 1024))}</strong>
                {preview.count < list.tracks.length && <p>{text('exportSkipped', list.tracks.length - preview.count)}</p>}
                <ol>{preview.sample.map((row, i) => <li key={i} className="truncate">
                  <small>{i + 1}.</small>{' '}
                  {[row.artist, row.title].filter(Boolean).join(' — ')}
                </li>)}</ol>
              </div>}
          </> : <p>{tr("Плейлист сохранит пути к локальным файлам. Для записей на другом диске в нём будет полный путь.")}</p>}
          {error && <p role="alert">{tr(error)}</p>}
          <Button primary disabled={busy || !list?.tracks.length || (portable && !preview?.text)} onClick={() => perform(true)}>
            {busy ? tr("Сохраняем…") : tr("Сохранить как…")}
          </Button>
          </div>
        </Modal>
      )}
    </>
  )
}
