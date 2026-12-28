import { tr, uiLocale } from './uiText.mjs'
import { useState, useEffect, useRef } from 'react'
import {
  Archive,
  ArchiveRestore,
  FolderPlus,
  FolderSearch,
  LibraryBig,
  ListMusic,
  Pause,
  Play,
  Trash2,
  RotateCcw,
  Check,
} from 'lucide-react'
import { Button, IconButton, Modal } from './panels'
import { call } from './player'
import { transition } from './Profiles'
import { writer } from './storage.mjs'
import { offlineText as offline } from './offlineText.mjs'
import { labels, readMissingTags, mergeMissingTags } from './reindexTags.mjs'
import './libraryCare.css'

const when = (ms) =>
  new Date(ms).toLocaleString(uiLocale(), {
    day: 'numeric',
    month: 'long',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    year: 'numeric',
  })
const bytes = (n) => (n > 1048576 ? (n / 1048576).toFixed(1) + tr(' МБ') : Math.ceil(n / 1024) + tr(' КБ'))

export function Backups({ close, name }) {
  const [rows, setRows] = useState(null)
  const [error, setError] = useState('')
  const [busy, wait] = useState(false)
  const [confirm, ask] = useState(null)
  const [copy, chooseCopy] = useState(null)
  const [page, setPage] = useState(0)
  const lock = useRef(false)
  const act = async (action, id) => {
    if (lock.current) return
    lock.current = true
    wait(true)
    setError('')
    try {
      if (action === 'playlists') {
        const lists = await call('backupPlaylists', id)
        chooseCopy({ id, lists })
        setPage(0)
        return
      }
      if (action === 'one') {
        await transition('backupRestorePlaylist', { snapshot: copy.id, slot: id.slot, playlist: id.id })
        return
      }
      if (action === 'restore') {
        await transition('backupRestore', id)
        return
      }
      if (action === 'create') {
        window.dispatchEvent(new Event('checkpoint'))
        await writer.flush()
        await call('backupCreate')
      }
      if (action === 'delete') await call('backupDelete', id)
      ask(null)
      setRows(await call('backupList'))
    } catch (e) {
      setError(action === 'one' || action === 'playlists' ? offline('copyFailed') : e.message)
    } finally {
      lock.current = false
      wait(false)
    }
  }
  useEffect(() => {
    act('list')
  }, [])
  return (
    <Modal
      title={tr('Резервные копии')}
      wide
      close={() => {
        if (!busy) {
          setError('')
          if (confirm) ask(null)
          else if (copy) chooseCopy(null)
          else close()
        }
      }}
    >
      <div className="backups">
        {copy ? (
          <>
            <h3>{offline('recoverList')}</h3>
            <p>
              {confirm
                ? offline('confirmCopy')
                : copy.lists.length
                  ? offline('chooseCopy')
                  : offline('copyNone')}
            </p>
            {(confirm ? [confirm] : copy.lists.slice(page * 15, (page + 1) * 15)).map((item) => (
              <div key={item.slot} className="backupRow">
                <ListMusic size={19} />
                <div className="grow">
                  <strong>{item.title || offline('listTitle')}</strong>
                  <small>{item.count ? offline('listCount', item.count) : offline('listEmpty')}</small>
                  {!!item.sample?.length && <small>{item.sample.filter(Boolean).join(' · ')}</small>}
                </div>
                {!confirm && (
                  <IconButton
                    title={offline('recoverList')}
                    icon={RotateCcw}
                    disabled={!item.count || busy}
                    onClick={() => ask(item)}
                  />
                )}
              </div>
            ))}
            <div className="careActions">
              <Button
                disabled={busy}
                onClick={() => {
                  setError('')
                  confirm ? ask(null) : chooseCopy(null)
                }}
              >
                {offline('cancel')}
              </Button>
              {confirm ? (
                <Button primary disabled={busy} onClick={() => act('one', confirm)}>
                  {tr('Восстановить')}
                </Button>
              ) : (
                copy.lists.length > 15 && (
                  <>
                    <Button disabled={busy || page === 0} onClick={() => setPage(page - 1)}>
                      {offline('previous')}
                    </Button>
                    <span>
                      {page + 1} / {Math.ceil(copy.lists.length / 15)}
                    </span>
                    <Button
                      disabled={busy || (page + 1) * 15 >= copy.lists.length}
                      onClick={() => setPage(page + 1)}
                    >
                      {offline('next')}
                    </Button>
                  </>
                )
              )}
            </div>
          </>
        ) : confirm ? (
          <>
            <h3>
              {confirm.action === 'restore'
                ? tr('Восстановить профиль «') + name + tr('»?')
                : tr('Удалить эту копию?')}
            </h3>
            <p>
              {confirm.row.damaged ? tr('Повреждённая копия') : when(confirm.row.createdAt)} ·{' '}
              {bytes(confirm.row.bytes)}
            </p>
            <p>
              {confirm.action === 'restore'
                ? tr(
                    'Сначала сохраним текущее состояние. Плеер перезапустит интерфейс, вернёт личные настройки, историю, очередь и плейлисты. Доступ к плейлистам нужно будет открыть заново. Текущие пути к музыке сохранятся.',
                  )
                : tr(
                    'Восстановить удалённую копию будет нельзя. Текущая медиатека и файлы останутся на месте.',
                  )}
            </p>
            <div className="careActions">
              <Button disabled={busy} onClick={() => ask(null)}>
                {tr('Отмена')}
              </Button>
              <Button primary disabled={busy} onClick={() => act(confirm.action, confirm.row.id)}>
                {confirm.action === 'restore' ? tr('Восстановить') : tr('Удалить')}
              </Button>
            </div>
          </>
        ) : (
          <>
            <div className="backupHead">
              <div className="grow">
                <h3>
                  {tr('Профиль «')}
                  {name}
                  {tr('»')}
                </h3>
                <p>
                  {tr(
                    'Копии хранятся на этом компьютере. В них входят списки, очередь, история, настройки и ссылки на ваши файлы. Аудиофайлы и данные входа в копию не входят.',
                  )}
                </p>
              </div>
              <Button icon={Archive} primary disabled={busy} onClick={() => act('create')}>
                {tr('Создать копию')}
              </Button>
            </div>
            {rows?.length === 0 && <p>{tr('Пока нет сохранённых копий.')}</p>}
            {rows?.map((row) => (
              <div key={row.id} className="backupRow">
                <ArchiveRestore size={19} />
                <div className="grow">
                  <strong>{row.damaged ? tr('Повреждённая копия') : when(row.createdAt)}</strong>
                  <small>
                    {row.damaged
                      ? tr('Проверка не пройдена')
                      : tr(row.automatic ? 'До восстановления' : 'Вручную') +
                        tr(' · Плейлисты ') +
                        row.lists +
                        tr(' · Файлы ') +
                        row.files +
                        tr(' · В очереди ') +
                        row.queue}{' '}
                    · {bytes(row.bytes)}
                  </small>
                </div>
                {!!row.lists && !row.damaged && (
                  <IconButton
                    title={offline('recoverList')}
                    icon={ListMusic}
                    disabled={busy}
                    onClick={() => act('playlists', row.id)}
                  />
                )}
                <IconButton
                  title={tr('Восстановить копию')}
                  icon={RotateCcw}
                  disabled={busy || row.damaged}
                  onClick={() => ask({ action: 'restore', row })}
                />
                <IconButton
                  title={tr('Удалить копию')}
                  icon={Trash2}
                  disabled={busy}
                  onClick={() => ask({ action: 'delete', row })}
                />
              </div>
            ))}
          </>
        )}
        {busy && <p role="status">{tr('Работаем с копиями…')}</p>}
        {error && (
          <div role="alert">
            {tr(error)} {!confirm && !copy && <Button onClick={() => act('list')}>{tr('Обновить')}</Button>}
          </div>
        )}
      </div>
    </Modal>
  )
}

// The database owns each checkpoint. The UI only requests one batch at a time.
// Its lifetime is that of the app, independent of the current route or dialog.
export function useLibraryScan({ setFiles, notice }) {
  const [job, save] = useState(null)
  const [error, fail] = useState('')
  const [busy, wait] = useState(false)
  const [offline, down] = useState(null)
  const [checking, report] = useState(null)
  const seq = useRef(0)
  async function load() {
    const n = ++seq.current
    try {
      const current = await call('libraryStatus')
      if (n === seq.current) {
        save(current)
        fail('')
      }
    } catch (e) {
      if (n === seq.current) fail(e.message)
    }
  }
  useEffect(() => {
    load()
    return window.music.events((event, data) => {
      if (event === 'folder-checked') report(data)
      if (event === 'service-down') {
        seq.current++
        down(data)
      }
      if (event === 'service-ready') {
        down(null)
        load()
        notice(tr("Фоновая служба восстановлена"))
      }
    })
  }, [])
  useEffect(() => {
    if (!job || job.paused || job.stage === 'review' || busy || offline || error) return
    const n = ++seq.current
    const timer = setTimeout(async () => {
      try {
        const next = await call('libraryStep', { id: job.id })
        if (seq.current !== n) return
        save(next)
        if (next?.stage === 'review') notice(tr("Проверка папки завершена. Результат в разделе «Мои файлы»."))
      } catch (e) {
        if (seq.current === n) fail(e.message)
      }
    }, 16)
    return () => {
      clearTimeout(timer)
      if (n === seq.current) seq.current++
    }
  }, [job, error, offline, busy])
  const action = async (method, opts = {}) => {
    if (busy) return
    const n = ++seq.current
    wait(true)
    fail('')
    try {
      if (method === 'libraryApply') {
        report({ id: job.id, done: 0, total: job.matched })
        await writer.flush()
      }
      const result = await call(method, { id: job?.id, ...opts })
      if (method === 'libraryApply') {
        setFiles(result.files)
        save(null)
        const label = job.mode === 'add' ? 'Добавлено файлов' : 'Обновлено путей'
        notice(
          tr(label) +
            ' · ' +
            result.changed +
            (result.conflicts ? tr(' · Владелец сохранён для ') + result.conflicts + tr(' файлов') : ''),
        )
        if (!result.mounted) await call('storageMount')
      } else if (n === seq.current) save(result)
    } catch (e) {
      if (seq.current === n) fail(e.message)
    } finally {
      report(null)
      wait(false)
    }
  }
  return {
    job,
    error,
    offline,
    busy,
    action,
    load,
    checking: busy && checking?.id === job?.id ? checking : null,
  }
}

export function ReindexTags({ files, replaceFiles, close, notice }) {
  const [preview, setPreview] = useState(null)
  const [progress, update] = useState(null)
  const [saving, wait] = useState(false)
  const [error, fail] = useState('')
  const controller = useRef(null)
  useEffect(() => () => controller.current?.abort(), [])
  async function check() {
    if (controller.current || saving) return
    const scan = new AbortController()
    controller.current = scan
    fail('')
    update(0)
    setPreview(null)
    try {
      const read = (keys) => call('readCatalogTags', keys)
      const plan = await readMissingTags(files, read, scan.signal, update)
      if (!scan.signal.aborted) setPreview(plan)
    } catch (e) {
      if (!scan.signal.aborted) fail(e.message)
    } finally {
      controller.current = null
      if (!scan.signal.aborted) update(null)
    }
  }
  async function apply() {
    if (!preview || saving) return
    wait(true)
    fail('')
    try {
      await writer.flush()
      const result = mergeMissingTags(files, preview)
      if (result.changed) {
        await call('storageWrite', { files: result.files })
        replaceFiles(result.files)
      }
      close()
      notice(tr('Обновлено записей · ') + result.changed)
    } catch (e) {
      fail(e.message)
      wait(false)
    }
  }
  const cancel = () => {
    if (saving) return
    controller.current?.abort()
    close()
  }
  return (
    <Modal title={tr("Обновить теги альбомов")} close={cancel}>
      <p>{tr("Прочитаем недостающие номера дисков и треков, исполнителей альбомов, годы и сведения о сборниках. Изменения увидят все профили на этом ПК. Ваши правки и файлы останутся без изменений.")}</p>
      {progress !== null && (
        <div role="status">{tr("Прочитано · ")}{progress}{tr(" из ")}{files.length}
          <progress aria-label={tr("Чтение тегов")} value={progress} max={files.length} />
        </div>
      )}
      {preview && (
        <>
          <h3>{tr("Записей к обновлению · ")}{preview.patches.size}</h3>
          {Object.entries(preview.counts).map(([field, count]) => (
            <div className="field" key={field}>{tr(labels[field])}<strong>{count}</strong></div>
          ))}
          {!!preview.skipped && <p>{tr("Не удалось прочитать · ")}{preview.skipped}{tr(". Эти записи пропустим.")}</p>}
          {!preview.patches.size && <p>{tr("Новых тегов нет.")}</p>}
        </>
      )}
      {error && <p role="alert">{tr(error)}</p>}
      <div className="careActions">
        <Button disabled={saving} onClick={cancel}>{progress === null ? tr("Закрыть") : tr("Отменить")}</Button>
        {progress === null && (
          <Button primary={!preview?.patches.size} disabled={saving} onClick={check}>
            {preview || error ? tr("Проверить снова") : tr("Проверить")}
          </Button>
        )}
        {!!preview?.patches.size && (
          <Button primary disabled={saving} onClick={apply}>{saving ? tr("Сохранение…") : tr("Применить")}</Button>
        )}
      </div>
    </Modal>
  )
}

export function FolderTools({ scan, health, owner, reindex }) {
  const { job, error, action, load, busy, offline } = scan
  const [checked, choose] = useState([])
  const [limit, more] = useState(12)
  useEffect(() => {
    choose([])
    more(12)
  }, [job?.id])
  const review = job?.stage === 'review'
  const repair = job?.mode === 'repair'
  const matches = job?.matches || []
  const verified = matches.filter((m) => m.verified).length
  const changes = repair ? verified + checked.length : job?.matched
  return (
    <div className="folderTools">
      <div className="careActions">
        <Button
          icon={FolderPlus}
          disabled={!!job || busy || !!offline}
          onClick={() => action('libraryChoose', { mode: 'add' })}
        >{tr("Добавить папку")}</Button>
        <Button
          icon={FolderSearch}
          disabled={!!job || busy || !!offline}
          onClick={() => action('libraryChoose', { mode: 'repair' })}
        >{tr("Найти перемещённые")}</Button>
        <Button icon={LibraryBig} disabled={busy} onClick={health}>{tr("Проверка медиатеки")}</Button>
        {reindex && (
          <Button icon={RotateCcw} disabled={!!job || busy || !!offline} onClick={reindex}>{tr("Обновить теги альбомов")}</Button>
        )}
      </div>
      {job && (
        <section className="scanCard panel" aria-label={tr("Проверка папки")}>
          <div className="scanLine">
            <div className="grow">
              <strong>
                {repair ? tr("Поиск файлов") : tr("Добавление папки")} · {job.folder}
              </strong>
              <small role="status">
                {offline
                  ? tr("Ждём фоновую службу")
                  : job.paused
                    ? tr("Приостановлено")
                    : review
                      ? tr("Проверка завершена")
                      : job.stage === 'list'
                        ? tr("Ищем музыку во вложенных папках")
                        : job.stage === 'compare'
                          ? tr("Сверяем медиатеку")
                          : tr("Читаем файлы")}
                {job.total > 0 ? ' · ' + job.done + tr(" из ") + job.total : ''}
              </small>
            </div>
            {!review && !error && (
              <IconButton
                title={job.paused ? tr("Продолжить проверку") : tr("Приостановить проверку")}
                disabled={busy || !!offline}
                icon={job.paused ? Play : Pause}
                onClick={() => action('libraryPause', { paused: !job.paused })}
              />
            )}
          </div>
          {!review && (
            <progress
              aria-label={tr("Ход проверки")}
              value={job.total ? job.done : undefined}
              max={job.total || 1}
            />
          )}
          {scan.checking && (
            <p role="status">{tr("Сверяем файлы · ")}{scan.checking.done}{tr(" из ")}{scan.checking.total}
            </p>
          )}
          {review && (
            <>
              <p>
                {repair
                  ? tr("Недоступно в медиатеке · ") + job.missing + tr(" · Совпадает содержимое · ") + verified
                  : tr("Новых треков · ") + job.matched + tr(" · Уже добавлено · ") + job.duplicates}
                {job.skipped > 0 && tr(" · Пропущено · ") + job.skipped}
              </p>
              {job.ambiguous > 0 && (
                <p>
                  {repair
                    ? tr("Неоднозначные совпадения оставим без изменений")
                    : tr("Возможные перемещения пропущены. Для них используйте «Найти перемещённые»")}{' '}
                  · {job.ambiguous}
                </p>
              )}
              {!repair && job.matched > 0 && (
                <p>
                  {job.inherited
                    ? tr("Владелец подключённой папки останется прежним.")
                    : tr("Новые файлы закрепятся за профилем «") +
                      owner +
                      tr("». У ранее подключённых папок сохранится владелец.")}{' '}{tr("Файлы доступны всем локальным профилям.")}</p>
              )}
              {repair && matches.length > verified && (
                <p>{tr("Для старых записей без контрольной суммы проверьте название и отметьте нужные совпадения вручную.")}</p>
              )}
              {matches.slice(0, limit).map((m) => (
                <label key={m.key} className="scanMatch">
                  {m.verified ? (
                    <Check size={17} />
                  ) : (
                    <input
                      type="checkbox"
                      checked={checked.includes(m.key)}
                      onChange={(e) =>
                        choose((old) => (e.target.checked ? [...old, m.key] : old.filter((k) => k !== m.key)))
                      }
                    />
                  )}
                  <span>
                    {m.from}
                    {m.from !== m.to && ' → ' + m.to}
                  </span>
                  <small>{m.verified ? tr("По содержимому") : tr("Только имя")}</small>
                </label>
              ))}
              {matches.length > limit && <Button onClick={() => more(limit + 50)}>{tr("Показать ещё")}</Button>}
            </>
          )}
          <div className="careActions">
            {review && job.matched > 0 && (
              <Button
                primary
                disabled={busy || !!offline || !changes}
                onClick={() => action('libraryApply', { allow: checked })}
              >
                {repair ? tr("Обновить пути") : tr("Добавить в медиатеку")} · {changes}
              </Button>
            )}
            <Button disabled={busy} onClick={() => action('libraryCancel')}>
              {review && !job.matched ? tr("Готово") : tr("Отменить проверку")}
            </Button>
          </div>
        </section>
      )}
      {error && (
        <p role="alert">
          {tr(error)}{' '}
          <button className="link" onClick={load}>{tr("Повторить")}</button>
        </p>
      )}
    </div>
  )
}

export function ServiceStatus({ offline }) {
  const [failed, setFailed] = useState(false)
  useEffect(() => setFailed(false), [offline])
  if (!offline) return null
  return (
    <div className="toast serviceStatus" role="status">
      {offline.retrying
        ? tr("Восстанавливаем фоновую службу · ") + offline.attempt + tr(" из 5")
        : failed
          ? tr('Не удалось запустить фоновую службу. Закройте плеер и выполните восстановление через MSI.')
          : tr("Фоновая служба остановлена")}
      {!offline.retrying && <Button onClick={() => call('serviceRetry').catch(() => setFailed(true))}>{tr("Запустить снова")}</Button>}
    </div>
  )
}
