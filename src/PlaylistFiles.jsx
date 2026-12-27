import { Choice } from './Choice'
import { tr } from './uiText.mjs'
import { useRef, useState } from 'react'
import { FileInput, FileOutput } from 'lucide-react'
import { Button, Modal } from './panels'
import { call } from './player'
import { writer } from './storage.mjs'

const fileMap = (files) => new Map(files.filter((t) => t.file).map((t) => [t.file, t]))
const countMessage = (added, total) =>
  added + tr(' из ') + total + (added < total ? tr(' · пропущено ') + (total - added) : '')

export function PlaylistFiles({ files, lists, saveList, notice }) {
  const [dialog, open] = useState(false)
  const [selected, select] = useState('')
  const [format, choose] = useState('m3u8')
  const [busy, setBusy] = useState(false)
  const [error, fail] = useState('')
  const pending = useRef(false)
  const list = lists.find((item) => item.id === selected) || lists[0]

  async function perform(exporting) {
    if (pending.current) return
    pending.current = true
    setBusy(true)
    fail('')
    try {
      const known = fileMap(files)
      await writer.flush()
      if (exporting) {
        const keys = list.tracks.map((t) => t.file).filter((key) => known.has(key))
        if (!keys.length) return fail(tr("В плейлисте нет записей из раздела «Мои файлы»."))
        const result = await call('playlistExport', { format, keys })
        if (!result) return
        open(false)
        notice(tr('Сохранено ') + countMessage(result.count, list.tracks.length))
      } else {
        const result = await call('playlistImport')
        if (!result) return
        const rows = result.keys.map((key) => known.get(key)).filter(Boolean)
        if (!rows.length)
          return fail(tr("Совпадений нет. Добавьте исходные записи в «Мои файлы» и повторите импорт."))
        saveList(result.title, rows)
        notice(
          tr('Добавлено в «') +
            result.title +
            tr('» · ') +
            countMessage(rows.length, result.keys.length + result.skipped),
        )
      }
    } catch (e) {
      fail(e.message)
    } finally {
      pending.current = false
      setBusy(false)
    }
  }

  return (
    <>
      <div className="hrow actions">
        <Button icon={FileInput} disabled={busy} onClick={() => perform(false)}>{tr("Импорт плейлиста")}</Button>
        <Button
          icon={FileOutput}
          disabled={busy || !lists.length}
          onClick={() => {
            fail('')
            open(true)
          }}
        >{tr("Экспорт плейлиста")}</Button>
      </div>
      {!dialog &&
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
          <label className="field">{tr("Формат")}<Choice value={format} disabled={busy} onChange={(e) => choose(e.target.value)}>
              <option value="m3u8">M3U8 · UTF-8</option>
              <option value="m3u">M3U · UTF-8</option>
              <option value="xspf">XSPF</option>
            </Choice>
          </label>
          <p>{tr("Плейлист сохранит пути к локальным файлам. Для записей на другом диске в нём будет полный путь.")}</p>
          {error && <p role="alert">{tr(error)}</p>}
          <Button primary disabled={busy || !list?.tracks.length} onClick={() => perform(true)}>
            {busy ? tr("Сохраняем…") : tr("Сохранить как…")}
          </Button>
        </Modal>
      )}
    </>
  )
}
