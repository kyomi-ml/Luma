import { tr } from './uiText.mjs'
import { useLayoutEffect, useRef, useState } from 'react'
import { Download, FolderOpen, Upload, UserRound } from 'lucide-react'
import { Button } from './panels'
import { call } from './player'
import { exportLayout, importLayout } from './homeLayout.mjs'
import './homeStart.css'

export function HomeStart({ choose, movement }) {
  return (
    <section className="homeStart" aria-labelledby="homeStartTitle">
      <div>
        <h2 id="homeStartTitle">{tr("С чего начнём?")}</h2>
        <p>{tr("Слушайте свои файлы без регистрации или войдите в Яндекс Музыку по коду. Приглашение нужно только для облака noctlume.")}</p>
      </div>
      <div className="homeStartActions">
        <Button primary icon={FolderOpen} pull={movement} onClick={() => choose('files')}>{tr("Мои файлы")}</Button>
        <Button icon={UserRound} pull={movement} onClick={() => choose('account')}>{tr("Яндекс Музыка")}</Button>
        <button className="skipStart" onClick={() => choose(null)}>{tr("Пропустить")}</button>
      </div>
    </section>
  )
}

export function LayoutTransfer({ value, change }) {
  const [busy, setBusy] = useState(false)
  const [status, report] = useState('')
  const root = useRef(null)
  const pending = useRef(false)
  const trigger = useRef(null)
  useLayoutEffect(() => {
    if (!busy && trigger.current) {
      trigger.current.focus({ preventScroll: true })
      trigger.current = null
    }
  }, [busy])
  async function transfer(action, button) {
    if (pending.current) return
    pending.current = true
    trigger.current = button
    setBusy(true)
    report('')
    try {
      if (action === 'export') {
        const json = JSON.stringify(exportLayout(value), null, 2)
        if (await call('exportPrefs', json, 'home')) report(tr("Раскладка сохранена в файл."))
        return
      }
      const data = await call('importPrefs')
      if (data == null || !root.current) return
      try {
        const layout = importLayout(data)
        change(layout)
        report(tr("Открыт предпросмотр. Нажмите «Готово», чтобы сохранить."))
      } catch (error) {
        report(tr(error.message))
      }
    } catch {
      report(
        action === 'export'
          ? 'Не удалось сохранить файл. Выберите другую папку.'
          : 'Не удалось открыть файл. Выберите небольшой JSON с раскладкой.',
      )
    } finally {
      pending.current = false
      setBusy(false)
    }
  }
  return (
    <section className="layoutTransfer" aria-label={tr("Перенос раскладки")} ref={root}>
      <div className="layoutFiles" aria-busy={busy}>
        <Button
          icon={Download}
          disabled={busy}
          aria-label={tr("Экспорт раскладки")}
          onClick={(event) => transfer('export', event.currentTarget)}
        >{tr("Экспорт")}</Button>
        <Button
          icon={Upload}
          disabled={busy}
          aria-label={tr("Импорт раскладки")}
          onClick={(event) => transfer('import', event.currentTarget)}
        >{tr("Импорт")}</Button>
      </div>
      <p className="muted" role="status">
        {status || tr("В JSON попадут только порядок и видимость блоков, а также стартовый раздел.")}
      </p>
    </section>
  )
}
