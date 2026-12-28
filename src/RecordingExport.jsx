import { useRef, useState } from 'react'
import { FileOutput } from 'lucide-react'
import { tr, trStatus } from './uiText.mjs'
import { Button, Modal } from './panels'
import { call } from './player'
import { writer } from './storage.mjs'

export function canExportRecording(t) {
  return t?.file && !t.file.startsWith('cloud-') && /^(?:MP3|MPEG.*Layer (?:3|III)|FLAC|WAV)\b/i.test(t.format)
}

export function RecordingExport({ track, close, notice }) {
  const working = useRef(false)
  const [busy, setBusy] = useState(false)
  const [error, fail] = useState('')
  async function save() {
    if (working.current) return
    working.current = true
    setBusy(true)
    fail('')
    try {
      await writer.flush()
      const result = await call('exportTagged', { file: track.file })
      if (result?.copied) {
        close()
        notice(tr('Копия с тегами сохранена'))
      }
    } catch (e) {
      fail(trStatus(e.message))
    } finally {
      working.current = false
      setBusy(false)
    }
  }
  return <Modal title={tr('Копия с тегами')} close={() => !working.current && close()}>
    <h3>{track.title}</h3>
    <p>{[track.artist, track.album, track.year].filter(Boolean).join(' · ')}</p>
    <p>{tr('В новую копию войдут основные теги, личные правки и доступная обложка. Исходный файл сохранится без изменений.')}</p>
    <p className="muted">{tr('MP3, FLAC и стерео WAV PCM. Дополнительные поля MP3 и WAV, например текст и комментарии, могут не сохраниться в копии.')}</p>
    {error && <p role="alert">{error}</p>}
    <Button primary icon={FileOutput} disabled={busy} onClick={save}>
      {busy ? tr('Сохраняем…') : tr('Сохранить как…')}
    </Button>
  </Modal>
}
