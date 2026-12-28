import { useEffect, useMemo, useRef, useState } from 'react'
import { Bookmark, BookmarkCheck, ChevronRight, Download, FileUp, LoaderCircle, X } from 'lucide-react'
import { Button, IconButton, Modal } from './panels'
import { Choice } from './Choice.jsx'
import { call } from './player'
import { tr } from './uiText.mjs'
import { exportLinks, linkInfo, listLinks, matchLinks, maxLinks, maxLinkBytes } from './soundCloudLinks.mjs'

const options = [
  ['all', 'Все'],
  ['soundcloudSearch', 'Треки'],
  ['soundcloudSets', 'Плейлисты'],
  ['soundcloudPeople', 'Авторы'],
  ['likes', 'Лайки'],
  ['reposts', 'Репосты'],
]
const groupTitles = {
  likes: 'Лайки',
  reposts: 'Репосты',
  tracks: 'Треки',
  users: 'Авторы',
  playlists: 'Плейлисты',
}

function LinkLabel({ row }) {
  const { artist, name, kind } = linkInfo(row)
  return (
    <span className="scLinkLabel">
      <strong dir="auto">{name}</strong>
      <small>
        {kind !== 'users' && artist + ' · '}
        {tr(groupTitles[row.group])}
      </small>
    </span>
  )
}

function LinkImport({ entries, onConfirm, close }) {
  const [text, update] = useState('')
  const [plan, preview] = useState(null)
  const [loading, busy] = useState(false)
  const [error, fail] = useState('')
  const input = useRef(null)
  const running = useRef(null)
  useEffect(
    () => () => {
      running.current?.worker?.terminate()
      running.current = null
    },
    [],
  )
  function inputChanged(value) {
    fail('')
    update(value)
    preview(null)
  }
  async function check(file) {
    if (running.current) return
    const session = {}
    running.current = session
    busy(true)
    fail('')
    preview(null)
    try {
      if (file && file.size > maxLinkBytes) throw Error('limit')
      const body = file ? await file.text() : text
      if (running.current !== session) return
      const worker = (session.worker = new Worker(new URL('./soundCloudLinks.worker.js', import.meta.url), {
        type: 'module',
      }))
      const result = await new Promise((ok, reject) => {
        worker.onmessage = ({ data }) => (data.error ? reject(Error(data.error)) : ok(data.result))
        worker.onerror = worker.onmessageerror = () => reject(Error('format'))
        worker.postMessage({ text: body, entries })
      })
      if (running.current === session) {
        preview(result)
        if (file) update('')
      }
    } catch (error) {
      if (running.current === session)
        fail(
          error.message === 'limit'
            ? 'Слишком большой список. Выберите файл до 1 МиБ.'
            : 'Не удалось прочитать список. Проверьте формат файла.',
        )
    } finally {
      session.worker?.terminate()
      if (running.current === session) {
        running.current = null
        busy(false)
      }
    }
  }
  return (
    <Modal title={tr('Добавить ссылки SoundCloud')} close={close}>
      <div className="scImport">
        <p>
          {tr(
            'Вставьте публичные ссылки по одной в строке или выберите TXT, CSV или JSON с адресами. Короткие и приватные ссылки пропустим.',
          )}
        </p>
        <input
          ref={input}
          type="file"
          accept=".json,.csv,.txt,.tsv"
          hidden
          disabled={loading}
          onChange={(event) => {
            const file = event.target.files?.[0]
            event.target.value = ''
            if (file) check(file)
          }}
        />
        <textarea
          aria-label={tr('Публичные ссылки')}
          autoComplete="off"
          spellCheck={false}
          rows={4}
          disabled={loading}
          placeholder="https://soundcloud.com/…"
          maxLength={maxLinkBytes + 1}
          value={text}
          onChange={(e) => inputChanged(e.target.value)}
        />
        <div className="scTools">
          <Button type="button" disabled={loading} onClick={() => input.current?.click()} icon={FileUp}>
            {tr('Выбрать файл')}
          </Button>
          <Button
            type="button"
            disabled={loading || !text.trim()}
            onClick={() => check()}
            icon={loading ? LoaderCircle : undefined}
          >
            {tr('Проверить')}
          </Button>
        </div>
        {error && <p role="alert">{tr(error)}</p>}
        {plan && (
          <div className="scPlan" role="status">
            <strong>
              {plan.links.length
                ? tr('Можно добавить') + ' · ' + plan.links.length
                : tr('Новых публичных ссылок нет')}
            </strong>
            <small>
              {tr('Уже есть') + ' · ' + plan.duplicates + ' / ' + tr('Сверх лимита') + ' · ' + plan.overflow}
            </small>
            {plan.links.slice(0, 3).map((row) => (
              <LinkLabel key={row.url} row={row} />
            ))}
            <small>
              {tr('Сохраняются только адреса без параметров и разделы. Ничего не отправляется в сеть.')}
            </small>
          </div>
        )}
        <div className="scTools">
          <Button onClick={close}>{tr('Отмена')}</Button>
          {!!plan?.links.length && (
            <Button primary onClick={() => onConfirm(plan.links)}>
              {tr('Добавить') + ' · ' + plan.links.length}
            </Button>
          )}
        </div>
      </div>
    </Modal>
  )
}

function Links({ entries, choose, disabled, remove, limit = 8 }) {
  const [page, setPage] = useState(0)
  const first = Math.min(page * limit, Math.max(0, Math.floor((entries.length - 1) / limit) * limit))
  return (
    <div className="scLinkList">
      {entries.slice(first, first + limit).map((row) => (
        <div key={row.url} className="scLinkRow">
          <button
            className="scChoose"
            type="button"
            disabled={disabled}
            onClick={() => choose(row.url)}
            title={row.url}
          >
            <LinkLabel row={row} />
            <ChevronRight size={15} />
          </button>
          {remove && <IconButton title={tr('Убрать ссылку')} icon={X} onClick={() => remove(row.url)} />}
        </div>
      ))}
      {entries.length > limit && (
        <div className="scTools">
          <Button disabled={!first} onClick={() => setPage(first / limit - 1)}>
            {tr('Назад')}
          </Button>
          <small>
            {first + 1}–{Math.min(entries.length, first + limit)} / {entries.length}
          </small>
          <Button disabled={first + limit >= entries.length} onClick={() => setPage(first / limit + 1)}>
            {tr('Далее')}
          </Button>
        </div>
      )}
    </div>
  )
}

export function SoundCloudLinks({
  link,
  active,
  disabled,
  choose,
  query,
  category,
  bookmarks,
  setBookmarks,
}) {
  const entries = useMemo(() => listLinks(bookmarks), [bookmarks])
  const [filter, setFilter] = useState('all')
  const [open, setOpen] = useState(false)
  const [undo, setUndo] = useState(null)
  const [importing, showImport] = useState(false)
  const [busy, saving] = useState(false)
  const [message, tell] = useState('')
  const results = useMemo(
    () => (query || open ? matchLinks(entries, query || '', query ? category : filter) : []),
    [entries, query, open, filter, category],
  )
  const saved = entries.some((row) => row.url === link?.url)
  function remove(url) {
    const row = entries.find((x) => x.url === url)
    if (!row) return
    setUndo({ row, index: entries.indexOf(row) })
    setBookmarks(entries.filter((x) => x.url !== url))
    tell('')
  }
  function add(items) {
    setBookmarks(listLinks([...items, ...entries]))
    setUndo(null)
    showImport(false)
    tell('')
    setFilter('all')
  }
  async function save() {
    if (busy) return
    saving(true)
    tell('')
    try {
      if (await call('saveDocument', { kind: 'playlist-json', text: exportLinks(entries) }))
        tell('Список ссылок сохранён')
    } catch {
      tell('Не удалось сохранить файл')
    } finally {
      saving(false)
    }
  }
  if (active && link && link.kind !== 'short')
    return (
      <div className="scTools">
        <Button
          icon={saved ? BookmarkCheck : Bookmark}
          disabled={!saved && entries.length >= maxLinks}
          aria-pressed={saved}
          onClick={() => (saved ? remove(link.url) : add([{ url: link.url, group: link.kind }]))}
        >
          {saved ? tr('В моих ссылках') : tr('Сохранить ссылку')}
        </Button>
        {!saved && entries.length >= maxLinks && (
          <small>{tr('Достигнут лимит ссылок') + ' · ' + maxLinks}</small>
        )}
      </div>
    )
  if (query)
    return results.length ? (
      <div className="scLocal">
        <small>
          {tr('В моих ссылках')} · {results.length}
        </small>
        <Links key={query + category} entries={results} choose={choose} disabled={disabled} limit={4} />
      </div>
    ) : null
  return (
    <details className="scShelf" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>
        {tr('Мои ссылки')}
        {!!entries.length && ' · ' + entries.length}
      </summary>
      {open && (
        <>
          <div className="scTools">
            {!!entries.length && (
              <Choice
                aria-label={tr('Показывать ссылки')}
                value={filter}
                onChange={(e) => setFilter(e.target.value)}
              >
                {options.map(([key, title]) => (
                  <option key={key} value={key}>
                    {tr(title)}
                  </option>
                ))}
              </Choice>
            )}
            <Button disabled={entries.length >= maxLinks} icon={FileUp} onClick={() => showImport(true)}>
              {tr('Добавить ссылки')}
            </Button>
            {!!entries.length && (
              <IconButton
                disabled={busy}
                title={tr('Сохранить ссылки в JSON')}
                icon={Download}
                onClick={save}
              />
            )}
          </div>
          {message && <small role="status">{tr(message)}</small>}
          {undo && entries.length < maxLinks && (
            <div className="scTools">
              <small>{tr('Ссылка убрана')}</small>
              <Button
                onClick={() => {
                  const next = [...entries]
                  next.splice(undo.index, 0, undo.row)
                  setBookmarks(listLinks(next))
                  setUndo(null)
                }}
              >
                {tr('Вернуть ссылку')}
              </Button>
            </div>
          )}
          {!results.length ? (
            <small>
              {entries.length
                ? tr('Здесь пока нет ссылок')
                : tr('Сохраните ссылку в плеере или добавьте список. Закладки видны только в этом профиле.')}
            </small>
          ) : (
            <Links key={filter} entries={results} choose={choose} disabled={disabled} remove={remove} />
          )}
          {importing && <LinkImport entries={entries} close={() => showImport(false)} onConfirm={add} />}
        </>
      )}
    </details>
  )
}
