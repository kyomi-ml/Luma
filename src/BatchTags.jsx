import { useState } from 'react'
import { ChevronLeft, ChevronRight } from 'lucide-react'
import { tr } from './uiText.mjs'
import { Button, IconButton } from './panels'
import { bulkFields, planTags } from './fileTags.mjs'
import './batchTags.css'

const pageSize = 12

export function BatchTags({ selected, source, save, cancel }) {
  const [values, set] = useState({})
  const [preview, show] = useState(null)
  const [error, fail] = useState('')
  const [busy, wait] = useState(false)
  const [page, move] = useState(0)
  const pages = preview && Math.ceil(preview.length / pageSize)
  function restore() {
    const changes = []
    for (const before of selected.values()) {
      const after = source(before)
      if (before === after) continue
      const fields = Object.keys(bulkFields).filter((key) => before[key] !== after[key])
      changes.push({ before, after, fields })
    }
    fail('')
    show(changes)
    move(0)
  }
  async function submit(event) {
    event.preventDefault()
    if (busy) return
    fail('')
    try {
      if (!preview) {
        const plan = planTags(selected.values(), values)
        if (!plan.length) return fail('Изменений нет. Заполните хотя бы одно поле новым значением.')
        show(plan)
        move(0)
        return
      }
      wait(true)
      await save(preview)
    } catch (e) {
      fail(e.message)
      wait(false)
    }
  }

  return (
    <form className="batchTags" onSubmit={submit}>
      <div>
        <h3>{preview ? tr('К изменению · ') + preview.length : tr('Личные теги · ') + selected.size}</h3>
        <small>{tr('Только в этом профиле. Файлы на диске и общие теги останутся без изменений.')}</small>
      </div>
      {preview ? (
        <>
          <div
            className="tagChanges"
            key={page}
            autoFocus
            tabIndex={0}
            role="region"
            aria-label={tr('Изменения тегов')}
          >
            {preview.slice(page * pageSize, (page + 1) * pageSize).map(({ before, after, fields }) => (
              <div key={before.file}>
                <strong>{before.title}</strong>
                {fields.map((key) => (
                  <div key={key} className="tagDifference">
                    <small>{tr(bulkFields[key])}</small>
                    <span>
                      {before[key] || '—'} <span aria-hidden="true">→</span> <b>{after[key] || '—'}</b>
                    </span>
                  </div>
                ))}
              </div>
            ))}
          </div>
          {pages > 1 && (
            <div className="healthBar">
              <IconButton
                title={tr('Предыдущие файлы')}
                icon={ChevronLeft}
                type="button"
                disabled={!page}
                onClick={() => move(page - 1)}
              />
              <small>
                {page + 1} / {pages}
              </small>
              <IconButton
                title={tr('Следующие файлы')}
                icon={ChevronRight}
                type="button"
                disabled={page + 1 >= pages}
                onClick={() => move(page + 1)}
              />
            </div>
          )}
        </>
      ) : (
        <>
          <div className="tagFields">
            {Object.entries(bulkFields).map(([field, label]) => {
              const number = ['year', 'discNumber', 'trackNumber'].includes(field)
              return (
                <label key={field}>
                  {field === 'trackNumber' ? tr('Начать нумерацию с') : tr(label)}
                  <input
                    autoFocus={field === 'album'}
                    maxLength={number ? 4 : 256}
                    inputMode={number ? 'numeric' : 'text'}
                    placeholder={tr('Без изменений')}
                    value={values[field] || ''}
                    onChange={(e) => {
                      set({ ...values, [field]: e.target.value })
                      fail('')
                    }}
                  />
                </label>
              )
            })}
          </div>
          <small>
            {tr('Дорожки нумеруются в порядке выбора. На каждом диске нумерация начинается заново.')}
          </small>
        </>
      )}
      {error && <small role="alert">{tr(error)}</small>}
      <div className="healthBar">
        <Button type="button" disabled={busy} onClick={cancel}>
          {tr('Отмена')}
        </Button>
        {!preview && [...selected.values()].some((t) => source(t) !== t) && (
          <Button type="button" onClick={restore}>
            {tr('Вернуть общие теги')}
          </Button>
        )}
        {preview && (
          <Button
            type="button"
            disabled={busy}
            onClick={() => {
              show(null)
              fail('')
            }}
          >
            {tr('Назад')}
          </Button>
        )}
        {/* Keep the previous label's wider glass canvas out of the first preview frame. */}
        <Button key={preview ? 'apply' : 'preview'} type="submit" primary disabled={busy}>
          {preview ? tr('Применить') : tr('Проверить изменения')}
        </Button>
      </div>
    </form>
  )
}
