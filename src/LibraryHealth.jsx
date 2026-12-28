import { Choice } from './Choice'
import { tr, uiLocale } from './uiText.mjs'
import { useDeferredValue, useEffect, useMemo, useRef, useState } from 'react'
import { BookmarkPlus, ChevronLeft, ChevronRight, Pencil, Play, Trash2, Square, SquareCheck } from 'lucide-react'
import { BatchTags } from './BatchTags'
import { OfflineHealth } from './OfflineHealth'
import { offlineText as offlineLabel } from './offlineText.mjs'
import { Button, IconButton, Tabs } from './panels'
import { clock } from './player'
import {
  categories,
  emptyFileRule,
  fields,
  indexFiles,
  missingTags,
  selectFiles,
  tagPatch,
  tagsOf,
} from './fileRules.mjs'
import './libraryHealth.css'

const pageSize = 32
const labels = Object.values(categories)

function EditTags({ track, editTrack, finish }) {
  const [values, set] = useState(() => tagsOf(track))
  const [error, fail] = useState('')
  const [busy, wait] = useState(false)
  const patch = tagPatch(track, values)
  const valid = values.title.trim() && Object.keys(patch).length > 0
  async function submit(event) {
    event.preventDefault()
    if (!valid || busy) return
    wait(true)
    fail('')
    try {
      await editTrack(track.id, patch)
      finish()
    } catch (e) {
      fail(e.message || 'Не удалось сохранить теги. Попробуйте ещё раз.')
      wait(false)
    }
  }
  return (
    <form className="healthEditor" onSubmit={submit}>
      <h3>{tr("Изменить теги")}</h3>
      <small>{tr("Изменятся общие теги медиатеки. Личные теги сохранят приоритет. Файл останется без изменений.")}</small>
      {Object.entries(fields).map(([key, label]) => (
        <label key={key}>
          {tr(label)}
          <input
            autoFocus={key === 'title'}
            required={key === 'title'}
            maxLength={256}
            value={values[key]}
            onChange={(e) => set({ ...values, [key]: e.target.value })}
            disabled={busy}
          />
        </label>
      ))}
      {error && <small role="alert">{tr(error)}</small>}
      <div className="healthBar">
        <Button onClick={finish} disabled={busy}>{tr("Отмена")}</Button>
        <Button primary type="submit" disabled={!valid || busy}>
          {busy ? tr("Сохранение…") : tr("Сохранить")}
        </Button>
      </div>
    </form>
  )
}

export function LibraryHealth({ files, source, saveTags, rules = [], saveRules, editTrack, play, close, lists, personal, scan }) {
  const [index, setIndex] = useState(null)
  const [rule, setRule] = useState(emptyFileRule)
  const [preset, setPreset] = useState('')
  const [name, rename] = useState('')
  const [action, setAction] = useState('')
  const [error, fail] = useState('')
  const [busy, wait] = useState(false)
  const [page, setPage] = useState(0)
  const [editing, edit] = useState(null)
  const [selected, select] = useState(null)
  const [batch, showBatch] = useState(false)
  const [checkOffline, showOffline] = useState(false)
  const [undo, remember] = useState(null)
  const scroller = useRef()
  const previous = useRef()
  const delayed = useDeferredValue(rule)
  const rows = useMemo(
    () => selectFiles(index?.files === files ? index : null, delayed),
    [index, files, delayed],
  )
  const ready = index?.files === files && delayed === rule
  const pages = Math.ceil(rows.length / pageSize)
  const current = Math.max(0, Math.min(page, pages - 1))
  const start = current * pageSize
  const duplicateName = rules.some((r) => r.name.toLowerCase() === name.trim().toLowerCase())
  useEffect(() => {
    const controller = new AbortController()
    indexFiles(files, controller.signal).then((result) => {
      if (!controller.signal.aborted) setIndex({ files, ...result })
    })
    return () => controller.abort()
  }, [files])
  useEffect(() => {
    if (scroller.current) scroller.current.scrollTop = 0
  }, [current, rule])
  useEffect(() => {
    if (editing || checkOffline || !ready || !previous.current || !scroller.current) return
    const { id, top } = previous.current
    previous.current = null
    scroller.current.scrollTop = top
    const target = Array.from(scroller.current.querySelectorAll('[data-health-id]')).find(
      (el) => el.dataset.healthId === String(id),
    )
    ;(id===null ? scroller.current.closest('.fileHealth')?.querySelector('[data-check-offline]') :
      target?.querySelector('.icon') || scroller.current)?.focus({ preventScroll: true })
  }, [editing, ready, checkOffline])

  function change(patch, selected = '') {
    setPage(0)
    setRule({ ...rule, ...patch })
    setPreset(selected)
    setAction('')
    fail('')
  }
  async function commit(event) {
    event.preventDefault()
    if (busy) return
    const remove = action === 'remove'
    const title = name.trim()
    if (!remove && (!title || duplicateName)) return
    wait(true)
    fail('')
    try {
      await saveRules(remove ? rules.filter((r) => r.name !== preset) : [{ name: title, rule }, ...rules])
      change(remove ? emptyFileRule : rule, remove ? '' : title)
    } catch (e) {
      fail(e.message || 'Не удалось сохранить правила. Попробуйте ещё раз.')
    } finally {
      wait(false)
    }
  }
  async function listen(track) {
    fail('')
    wait(true)
    try {
      await play(track, rows)
      close()
    } catch (e) {
      fail(e.message || 'Не удалось воспроизвести файл.')
      wait(false)
    }
  }
  function toggle(track) {
    const next = new Map(selected)
    if (next.has(track.file)) next.delete(track.file)
    else next.set(track.file, track)
    select(next)
  }
  async function revert() {
    if (busy || !undo) return
    fail('')
    wait(true)
    try {
      await undo()
      remember(null)
    } catch (e) {
      fail(e.message)
    } finally {
      wait(false)
    }
  }
  if (editing) return <EditTags track={source(editing)} editTrack={editTrack} finish={() => edit(null)} />
  if (checkOffline) return <OfflineHealth {...{files,lists,personal,scan,close}} back={()=>showOffline(false)} />
  if (batch) return (
    <BatchTags
      selected={selected}
      source={source}
      cancel={() => showBatch(false)}
      save={async (plan) => {
        const revertTags = await saveTags(plan)
        remember(() => revertTags)
        select(null)
        showBatch(false)
      }}
    />
  )
  const filters = Object.entries(categories).map(([value, label]) => (
    <option key={value} value={value}>
      {tr(label)}
    </option>
  ))
  return (
    <div className="fileHealth">
      <fieldset disabled={busy} className="healthFilters">
        <div className="healthBar">
          <div className="healthTabs">
            <Tabs
              values={labels}
              value={categories[rule.category]}
              label={tr('Категория файлов')}
              onChange={(label) => change({ category: Object.keys(categories)[labels.indexOf(label)] })}
            />
          </div>
          <Choice
            className="healthMobile"
            aria-label={tr('Категория файлов')}
            value={rule.category}
            onChange={(e) => change({ category: e.target.value })}
          >
            {filters}
          </Choice>
          <Choice
            aria-label={tr('Длительность файла')}
            value={rule.duration}
            onChange={(e) => change({ duration: Number(e.target.value) })}
          >
            {[0, 2, 3, 5, 8, 15].map((value) => (
              <option key={value} value={value}>
                {value ? tr('До ') + value + tr(' мин') : tr('Любая длина')}
              </option>
            ))}
          </Choice>
        </div>
        {rule.category === 'duplicates' && (
          <small>
            {tr(
              'У похожих записей совпадают название и исполнитель. Если исполнитель неизвестен, сравнивается длительность. Файлы останутся на диске.',
            )}
          </small>
        )}
        <div className="healthBar">
          <input
            className="grow"
            placeholder={tr('Трек, исполнитель, альбом, формат')}
            aria-label={tr('Поиск по файлам')}
            maxLength={160}
            value={rule.query}
            onChange={(e) => change({ query: e.target.value })}
          />
          {rules.length > 0 && (
            <Choice
              aria-label={tr('Мои подборки')}
              value={preset}
              onChange={(e) => {
                const choice = rules.find((r) => r.name === e.target.value)
                change(choice?.rule || emptyFileRule, e.target.value)
              }}
            >
              <option value="">{tr('Мои подборки')}</option>
              {rules.map((r) => (
                <option key={r.name} value={r.name}>
                  {r.name}
                </option>
              ))}
            </Choice>
          )}
          {preset ? (
            <IconButton title={tr('Удалить подборку')} icon={Trash2} onClick={() => setAction('remove')} />
          ) : (
            <IconButton
              title={tr('Сохранить подборку')}
              icon={BookmarkPlus}
              onClick={() => {
                rename('')
                setAction('save')
              }}
            />
          )}
        </div>
      </fieldset>
      {action && (
        <form className="healthSave" onSubmit={commit}>
          {action === 'save' ? (
            <>
              <input
                autoFocus
                placeholder={tr('Название подборки')}
                aria-label={tr('Название подборки')}
                required
                maxLength={64}
                value={name}
                onChange={(e) => rename(e.target.value)}
              />
              <small>
                {duplicateName
                  ? tr('Это название уже занято')
                  : tr('Новые файлы и правки тегов обновят подборку автоматически.')}
              </small>
            </>
          ) : (
            <strong>
              {tr('Удалить подборку «')}
              {preset}
              {tr('»? Все файлы сохранятся.')}
            </strong>
          )}
          <div className="healthBar">
            <Button onClick={() => setAction('')} disabled={busy}>
              {tr('Отмена')}
            </Button>
            <Button
              primary
              type="submit"
              disabled={busy || (action === 'save' && (!name.trim() || duplicateName))}
            >
              {action === 'save' ? tr('Сохранить') : tr('Удалить')}
            </Button>
          </div>
        </form>
      )}
      {error && <small role="alert">{tr(error)}</small>}
      {selected && (
        <div className="healthBar">
          <Button onClick={() => select(null)}>{tr('Отменить выбор')}</Button>
          <Button
            disabled={!ready || !rows.length}
            onClick={() => {
              const next = new Map(selected)
              for (const track of rows.slice(start, start + pageSize)) next.set(track.file, track)
              select(next)
            }}
          >
            {tr('Выбрать страницу')}
          </Button>
          <Button primary disabled={!selected.size} onClick={() => showBatch(true)}>
            {tr('Изменить теги · ')}
            {selected.size}
          </Button>
        </div>
      )}
      <div className="healthBar">
        <small role="status">
          {ready ? tr('Найдено · ') + rows.length.toLocaleString(uiLocale()) : tr('Проверяем файлы…')}
        </small>
        {!selected && scan && (
          <Button
            data-check-offline=""
            disabled={busy}
            onClick={() => {
              previous.current = { id: null, top: scroller.current?.scrollTop || 0 }
              showOffline(true)
            }}
          >
            {offlineLabel('checkOffline')}
          </Button>
        )}
        {!selected && (
          <Button disabled={busy || !ready || !rows.length} onClick={() => select(new Map())}>
            {tr('Изменить несколько')}
          </Button>
        )}
        {!selected && undo && (
          <Button disabled={busy} onClick={revert}>
            {tr('Отменить правки')}
          </Button>
        )}
        {pages > 1 && (
          <div className="hrow">
            <IconButton
              title={tr('Предыдущие файлы')}
              icon={ChevronLeft}
              disabled={!current}
              onClick={() => setPage(current - 1)}
            />
            <small>
              {current + 1} / {pages}
            </small>
            <IconButton
              title={tr('Следующие файлы')}
              icon={ChevronRight}
              disabled={current + 1 >= pages}
              onClick={() => setPage(current + 1)}
            />
          </div>
        )}
      </div>
      <div
        className="healthRows"
        ref={scroller}
        tabIndex={-1}
        aria-busy={!ready}
        aria-label={tr('Результаты проверки')}
      >
        {ready && !rows.length && (
          <p className="muted">
            {files.length ? tr('По этим условиям файлов нет.') : tr('Добавьте файлы или папку в медиатеку.')}
          </p>
        )}
        {ready &&
          rows.slice(start, start + pageSize).map((t) => {
            const missing = missingTags(t)
            const details = [
              tagsOf(t).artist,
              t.album,
              t.discNumber && tr('Диск') + ' ' + t.discNumber,
              t.trackNumber && '#' + t.trackNumber,
              t.format,
              t.seconds > 0 && clock(t.seconds),
            ]
              .filter(Boolean)
              .join(' · ')
            return (
              <div key={t.id} data-health-id={t.id} className="healthRow">
                <button
                  disabled={busy}
                  role={selected ? 'checkbox' : undefined}
                  aria-checked={selected ? selected.has(t.file) : undefined}
                  onClick={() => (selected ? toggle(t) : listen(t))}
                  aria-label={selected ? t.title : tr('Слушать ') + t.title}
                >
                  {selected ? (
                    selected.has(t.file) ? (
                      <SquareCheck aria-hidden="true" />
                    ) : (
                      <Square aria-hidden="true" />
                    )
                  ) : (
                    <Play aria-hidden="true" />
                  )}
                  <span className="grow">
                    <strong className="truncate">{t.title || tr('Без названия')}</strong>
                    <small className="truncate" title={details}>
                      {details}
                    </small>
                    {missing.length > 0 && (
                      <small className="truncate">
                        {tr('Нет тегов · ')}
                        {missing.map((k) => tr(fields[k]).toLowerCase()).join(', ')}
                      </small>
                    )}
                  </span>
                </button>
                {!selected && (
                  <IconButton
                    title={tr('Изменить теги · ') + t.title}
                    icon={Pencil}
                    disabled={busy}
                    onClick={() => {
                      previous.current = { id: t.id, top: scroller.current.scrollTop }
                      edit(t)
                    }}
                  />
                )}
              </div>
            )
          })}
      </div>
    </div>
  )
}
