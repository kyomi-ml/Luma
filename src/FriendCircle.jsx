import { useState, useRef, useMemo, useEffect } from 'react'
import { ArrowLeft, RefreshCw, Play, Trash2 } from 'lucide-react'
import { call } from './player'
import { Button, IconButton } from './panels'
import { Choice } from './Choice.jsx'
import { uiLocale } from './uiText.mjs'
import { circleTracks, findItems, playableSnapshot, positionValue } from './circleModel.mjs'
import './circle.css'

const t = (ru, en) => (uiLocale().startsWith('en') ? en : ru)
const stamp = (sec) => Math.floor(sec / 60) + ':' + String(sec % 60).padStart(2, '0')
const key = () => crypto.randomUUID().replaceAll('-', '')
const rpc = (action, data = {}) => call('cloud', { op: 'circle', entry: { action, ...data } })

function Contacts({ people, expires, send, disabled, invite, grant }) {
  const [code, setCode] = useState('')
  const [remove, ask] = useState('')
  const [now, setNow] = useState(Date.now)
  useEffect(() => {
    setNow(Date.now())
    if (expires > Date.now()) {
      const id = setTimeout(() => setNow(Date.now()), expires - Date.now() + 30)
      return () => clearTimeout(id)
    }
  }, [expires])
  return (
    <section className="circleContacts">
      <p>
        {t(
          'Код нужен только для знакомства внутри noctlume. Оба участника должны войти в облако через Яндекс.',
          'Use a code to connect inside noctlume. Both people need to sign in to the cloud with Yandex.',
        )}
      </p>
      {expires > now ? (
        <>
          {invite && (
            <input
              readOnly
              aria-label={t('Код друга', 'Friend code')}
              value={invite}
              onFocus={(e) => e.target.select()}
            />
          )}
          <div className="circleLine">
            <small>
              {t('Действует до ', 'Valid until ')}
              {new Date(expires).toLocaleTimeString(uiLocale())}
            </small>
            <Button disabled={disabled} onClick={() => send('cancel', {}, () => grant(''))}>
              {t('Отозвать код', 'Revoke code')}
            </Button>
          </div>
        </>
      ) : (
        <Button disabled={disabled} onClick={() => send('invite', {}, (result) => grant(result.code))}>
          {t('Создать код на 15 минут', 'Create a 15-minute code')}
        </Button>
      )}
      <form
        className="circleLine"
        onSubmit={(e) => {
          e.preventDefault()
          if (code.trim().length === 24) send('join', { code: code.trim() }, () => setCode(''))
        }}
      >
        <input
          placeholder={t('Код от друга', 'Code from a friend')}
          aria-label={t('Код от друга', 'Code from a friend')}
          value={code}
          spellCheck={false}
          autoComplete="off"
          maxLength={32}
          onChange={(e) => setCode(e.target.value)}
        />
        <Button type="submit" disabled={disabled || !/^[\w-]{24}$/.test(code.trim())}>
          {t('Отправить запрос', 'Request access')}
        </Button>
      </form>
      {people.map((person) => (
        <div key={person.id} className="circleLine circleItem">
          <strong>{person.name}</strong>
          {!person.active &&
            (person.incoming ? (
              <Button disabled={disabled} onClick={() => send('approve', { pair: person.id })}>
                {t('Подтвердить', 'Accept')}
              </Button>
            ) : (
              <small>{t('Ожидает ответа', 'Pending')}</small>
            ))}
          <Button
            disabled={disabled}
            onClick={() => {
              if (remove !== person.id) return ask(person.id)
              send('remove', { pair: person.id }, () => ask(''))
            }}
          >
            {remove === person.id ? t('Подтвердить удаление', 'Confirm removal') : t('Удалить', 'Remove')}
          </Button>
          {remove === person.id && (
            <>
              <p>
                {t(
                  'Общие записи и обсуждения исчезнут у обоих. Сохранённые копии останутся.',
                  'Shared entries and comments will be removed for both of you. Saved copies will stay.',
                )}
              </p>
              <Button onClick={() => ask('')}>{t('Отмена', 'Cancel')}</Button>
            </>
          )}
        </div>
      ))}
    </section>
  )
}

function Share({ contacts, lists, favorites, disabled, publish }) {
  const [type, kind] = useState('like')
  const [query, filter] = useState('')
  const [selected, select] = useState('')
  const [who, choose] = useState('')
  const [comments, allow] = useState(false)
  const list = type === 'playlist'
  const source = list ? lists : favorites
  const entries = useMemo(() => findItems(source, query), [source, query])
  const item = entries.find((x) => String(x.id) === selected)
  const plan = useMemo(() => circleTracks(!item ? [] : list ? item.tracks : [item]), [list, item])
  const label = (entry) => [entry.artist, entry.title].filter(Boolean).join(' — ')
  const title = item ? label(item).slice(0, 160) : ''
  const ready =
    !!title && contacts.some((c) => c.id === who) && plan.valid.length > 0 && plan.valid.length <= 1000
  const data = { pair: who, kind: type, title, tracks: plan.valid, discussion: comments }
  // Keep the operation ID stable across a transport timeout. A change to the
  // intended recipient, selection or permission always receives a new ID.
  const mutation = useMemo(() => key(), [item, who, type, comments])
  return (
    <form
      className="circleShare"
      onSubmit={(e) => {
        e.preventDefault()
        if (ready)
          publish({ id: mutation, ...data }, () => {
            select('')
            choose('')
            allow(false)
            filter('')
          })
      }}
    >
      <label>
        {t('Получатель', 'Recipient')}
        <Choice value={who} onChange={(e) => choose(e.target.value)}>
          <option value="">{t('Выберите друга', 'Select a friend')}</option>
          {contacts.map((c) => (
            <option key={c.id} value={c.id}>
              {c.name}
            </option>
          ))}
        </Choice>
      </label>
      <label>
        {t('Поделиться', 'Share')}
        <Choice
          value={type}
          onChange={(e) => {
            kind(e.target.value)
            filter('')
            select('')
          }}
        >
          <option value="like">{t('Один лайк', 'One favourite')}</option>
          <option value="playlist">{t('Копия плейлиста', 'Playlist snapshot')}</option>
        </Choice>
      </label>
      <input
        type="search"
        value={query}
        onChange={(e) => {
          filter(e.target.value)
          select('')
        }}
        placeholder={t('Найти по названию', 'Filter by title')}
        aria-label={t('Найти по названию', 'Filter by title')}
      />
      <Choice
        value={selected}
        aria-label={t('Выбор записи', 'Select entry')}
        onChange={(e) => select(e.target.value)}
      >
        <option value="">
          {entries.length ? t('Выберите запись', 'Choose an entry') : t('Ничего не найдено', 'No results')}
        </option>
        {entries.map((entry) => (
          <option key={entry.id} value={entry.id}>
            {label(entry)}
          </option>
        ))}
      </Choice>
      {item && (
        <div className="circlePreview">
          <strong>{title}</strong>
          <p>
            {t('Треки Яндекса', 'Yandex tracks')} · {plan.valid.length} · {t('Пропущено', 'Skipped')} ·{' '}
            {plan.omitted}
          </p>
          {plan.valid.length > 1000 && (
            <p>{t('Выберите список до 1 000 треков.', 'Choose a list of up to 1,000 tracks.')}</p>
          )}
          <p>
            {t(
              'Друг получит название и список треков. Доступны прослушивание и личная копия. Свои файлы, история и будущие изменения не передаются.',
              'Your friend receives the title and track list for playback and personal copying. Files, history and future changes stay private.',
            )}
          </p>
          <label className="circleLine">
            <input type="checkbox" checked={comments} onChange={(e) => allow(e.target.checked)} />
            {t('Разрешить обсуждение', 'Allow comments')}
          </label>
        </div>
      )}
      <Button primary type="submit" disabled={disabled || !ready}>
        {t('Поделиться с другом', 'Share with friend')}
      </Button>
    </form>
  )
}

function Thread({ item, reload, run, disabled, back, p, copy, privateMode, name }) {
  const [position, setPosition] = useState(0)
  const [at, time] = useState('0:00')
  const [message, setMessage] = useState('')
  const [confirm, ask] = useState('')
  const [snapshot, cache] = useState(null)
  const [limit, more] = useState(30)
  const mutation = useMemo(() => key(), [item.id, position, at, message])
  const current = item.tracks[position]
  const sec = positionValue(at, current.seconds)
  const send = (action, entry = {}, done) =>
    run(async () => {
      await rpc(action, { post: item.id, ...entry })
      done?.()
      await reload(['hide', 'retract'].includes(action) ? '' : item.id)
    })
  const useTracks = (operation, index = null, offset = 0) =>
    run(async (valid) => {
      const untouched = p.watchSelection()
      const access = await rpc('read', { post: item.id })
      if (!valid()) return
      const entries = await call(
        'sharedTracks',
        access.tracks.map((x) => x.id),
      )
      const { rows, positions } = playableSnapshot(access.tracks, entries)
      if (!valid()) return
      await rpc('read', { post: item.id })
      if (!valid()) return
      cache({ rows, positions })
      // General play starts at the first available song. A clicked row or
      // a comment always addresses exactly one original playlist position.
      const slot = index === null ? 0 : positions[index]
      if (!rows.length || (operation === 'play' && !rows[slot]))
        throw Error(
          t('Эта запись недоступна на вашем аккаунте.', 'This item is unavailable for your account.'),
        )
      if (operation === 'copy') {
        await copy(item.title, rows)
        return t('Сохранена независимая копия', 'Independent copy saved') + ' · ' + rows.length
      }
      if (operation === 'play' && untouched()) {
        const row = rows[slot]
        await p.play(rows, slot, false, false, { at: Math.min(offset, Math.max(0, row.seconds - 0.1)) })
      }
    })
  const remove = item.own ? 'retract' : 'hide'
  const confirmButton = (action, title, warning, data = {}) =>
    confirm === action ? (
      <div className="circleLine">
        <p>{warning}</p>
        <Button disabled={disabled} onClick={() => send(action, data, () => ask(''))}>
          {t('Подтвердить', 'Confirm')}
        </Button>
        <Button onClick={() => ask('')}>{t('Отмена', 'Cancel')}</Button>
      </div>
    ) : (
      <Button disabled={disabled} onClick={() => ask(action)}>
        {title}
      </Button>
    )
  return (
    <section className="circleThread">
      <div className="circleLine">
        <IconButton
          title={t('К ленте', 'Back to feed')}
          icon={ArrowLeft}
          disabled={disabled}
          onClick={back}
        />
        <strong>{item.title}</strong>
        <small>
          {name} · {item.tracks.length}
        </small>
      </div>
      <div className="circleLine">
        <Button icon={Play} primary disabled={disabled} onClick={() => useTracks('play')}>
          {t('Слушать', 'Play')}
        </Button>
        <Button disabled={disabled} onClick={() => useTracks('load')}>
          {t('Показать треки', 'Show tracks')}
        </Button>
        {!item.own && (
          <Button disabled={disabled} onClick={() => useTracks('copy')}>
            {t('Скопировать доступные', 'Copy available tracks')}
          </Button>
        )}
      </div>
      {!snapshot && (
        <small>
          {t(
            'Проверка треков использует ваш доступ к Яндекс Музыке.',
            'Tracks are checked using your Yandex Music access.',
          )}
        </small>
      )}
      {snapshot && (
        <>
          {item.tracks.slice(0, limit).map((track, i) => {
            const row = snapshot.rows[snapshot.positions[i]]
            return (
              <button
                key={i}
                className="circleLine circleItem"
                disabled={!row || disabled}
                onClick={() => useTracks('play', i)}
              >
                <small>{i + 1}</small>
                <span>
                  {row ? [row.artist, row.title].filter(Boolean).join(' — ') : t('Недоступно', 'Unavailable')}
                </span>
                <small>{stamp(track.seconds)}</small>
              </button>
            )
          })}
          {item.tracks.length > limit && <Button onClick={() => more(limit + 50)}>{t('Ещё', 'More')}</Button>}
        </>
      )}
      {item.discussion && (
        <>
          {item.comments.map((note) => (
            <div key={note.id} className="circleLine circleItem">
              <button
                className="link"
                disabled={disabled}
                onClick={() => useTracks('play', note.position, note.at)}
              >
                #{note.position + 1} · {stamp(note.at)}
              </button>
              <span>
                <small>{note.own ? t('Вы', 'You') : name}</small> {note.message}
              </span>
              {(item.own || !!note.own) && (
                <IconButton
                  title={t('Удалить комментарий', 'Delete comment')}
                  icon={Trash2}
                  disabled={disabled}
                  onClick={() => send('erase', { id: note.id })}
                />
              )}
            </div>
          ))}
          {!privateMode && (
            <form
              className="circleLine"
              onSubmit={(e) => {
                e.preventDefault()
                if (message.trim() && sec !== null)
                  send('comment', { id: mutation, position, at: sec, message: message.trim() }, () =>
                    setMessage(''),
                  )
              }}
            >
              <label>
                {t('Трек', 'Track')}
                <input
                  type="number"
                  min={1}
                  max={item.tracks.length}
                  value={position + 1}
                  onChange={(e) => {
                    const n = Number(e.target.value) - 1
                    if (item.tracks[n]) {
                      setPosition(n)
                      time('0:00')
                    }
                  }}
                />
              </label>
              <label>
                {t('Мин:сек', 'Min:sec')}
                <input
                  type="text"
                  maxLength={8}
                  value={at}
                  aria-invalid={sec === null}
                  onChange={(e) => time(e.target.value)}
                />
              </label>
              {String(p.active?.id) === current.id && !p.privateTrack && (
                <Button
                  type="button"
                  onClick={() => time(stamp(Math.min(current.seconds, Math.floor(p.elapsed))))}
                >
                  {t('Сейчас', 'Now')}
                </Button>
              )}
              <input
                aria-label={t('Комментарий', 'Comment')}
                placeholder={t('Комментарий', 'Comment')}
                maxLength={500}
                value={message}
                onChange={(e) => setMessage(e.target.value)}
              />
              <Button type="submit" disabled={disabled || !message.trim() || sec === null}>
                {t('Отправить', 'Post')}
              </Button>
            </form>
          )}
        </>
      )}
      <div className="circleLine">
        {item.own &&
          (item.discussion ? (
            confirmButton(
              'discussion',
              t('Закрыть обсуждение', 'Close discussion'),
              t('Комментарии будут удалены.', 'All comments will be deleted.'),
              { enabled: false },
            )
          ) : (
            <Button disabled={disabled} onClick={() => send('discussion', { enabled: true })}>
              {t('Разрешить обсуждение', 'Allow discussion')}
            </Button>
          ))}
        {confirmButton(
          remove,
          item.own ? t('Отозвать доступ', 'Revoke access') : t('Скрыть запись', 'Hide entry'),
          item.own
            ? t(
                'Общая запись и комментарии исчезнут. Сохранённые копии останутся.',
                'The entry and comments will disappear. Saved copies will stay.',
              )
            : t(
                'Запись скроется из ленты, ваши комментарии удалятся.',
                'This entry will be hidden and your comments removed.',
              ),
        )}
      </div>
    </section>
  )
}

export default function FriendCircle({ p, copy, lists, favorites, privateMode }) {
  const [tab, select] = useState('feed')
  const [data, set] = useState(null)
  const [invite, grant] = useState('')
  const [status, tell] = useState('')
  const [loading, busy] = useState(false)
  const [error, warn] = useState('')
  const [post, show] = useState(null)
  const [filter, choose] = useState('all')
  const active = useRef(true)
  const lock = useRef(false)
  const disabled = loading
  const valid = () => active.current
  async function run(task) {
    if (lock.current || !valid()) return
    lock.current = true
    busy(true)
    warn('')
    tell('')
    try {
      const message = await task(valid)
      if (valid() && typeof message === 'string') tell(message)
    } catch (e) {
      if (valid()) warn(e.message || t('Не удалось обновить список.', 'Could not update the list.'))
    } finally {
      lock.current = false
      if (valid()) busy(false)
    }
  }
  async function reload(id = '') {
    const next = await rpc('list')
    if (!valid()) return
    set(next)
    if (!next.expires) grant('')
    if (!id || !next.posts.some((p) => p.id === id)) show(null)
    else {
      const selected = await rpc('read', { post: id })
      if (valid()) show(selected)
    }
  }
  function send(action, entry, done) {
    run(async (valid) => {
      const answer = await rpc(action, entry)
      if (!valid()) return
      done?.(answer)
      await reload()
      if (action === 'publish') select('feed')
    })
  }
  useEffect(() => {
    active.current = true
    run(() => reload())
    return () => {
      active.current = false
    }
  }, [])
  const people = data?.people || []
  const friends = people.filter((person) => person.active)
  const name = (pair) => people.find((friend) => friend.id === pair)?.name || '—'
  const filtered = (data?.posts || []).filter((row) => filter === 'all' || filter === row.kind)
  return (
    <div className="circle">
      <div className="circleLine">
        {!post && (
          <>
            {[
              ['feed', t('Лента', 'Feed')],
              ['people', t('Друзья', 'Friends') + ' · ' + friends.length],
              ...(friends.length && !privateMode ? [['share', t('Поделиться', 'Share')]] : []),
            ].map(([key, title]) => (
              <button
                key={key}
                type="button"
                className="circleTab"
                disabled={disabled}
                aria-pressed={tab === key}
                onClick={() => {
                  select(key)
                  warn('')
                  tell('')
                }}
              >
                {title}
              </button>
            ))}
          </>
        )}
        <IconButton
          title={t('Обновить ленту', 'Refresh feed')}
          icon={RefreshCw}
          disabled={disabled}
          onClick={() => run(() => reload(post?.id))}
        />
      </div>
      {error && <p role="alert">{error}</p>}
      {(status || loading) && <p role="status">{loading ? t('Обновление…', 'Updating…') : status}</p>}
      {privateMode && (
        <p>
          {t(
            'В приватном режиме публикации и комментарии отключены.',
            'Sharing and commenting are disabled in private mode.',
          )}
        </p>
      )}
      {post ? (
        <Thread
          key={post.id}
          item={post}
          {...{ reload, run, disabled, p, copy, privateMode }}
          name={name(post.pair)}
          back={() => show(null)}
        />
      ) : (
        data &&
        (tab === 'people' ? (
          <Contacts {...{ people, send, disabled, invite, grant }} expires={data.expires} />
        ) : tab === 'share' && !privateMode && friends.length ? (
          <Share
            contacts={friends}
            {...{ lists, favorites, disabled }}
            publish={(entry, done) => send('publish', entry, done)}
          />
        ) : (
          <>
            {data.posts.length > 0 && (
              <Choice
                value={filter}
                onChange={(e) => choose(e.target.value)}
                aria-label={t('Тип публикации', 'Entry type')}
              >
                <option value="all">{t('Все', 'All')}</option>
                <option value="like">{t('Лайки', 'Favourites')}</option>
                <option value="playlist">{t('Плейлисты', 'Playlists')}</option>
              </Choice>
            )}
            {!filtered.length && (
              <p>
                {t(
                  'Здесь появятся записи, которыми вы и ваши друзья решили поделиться. Профиль и история закрыты.',
                  'You will see entries shared by you and your friends here. Your profile and history stay private.',
                )}
              </p>
            )}
            {filtered.map((entry) => (
              <button
                type="button"
                key={entry.id}
                className="circleLine circleItem"
                disabled={disabled}
                onClick={() => run(() => reload(entry.id))}
              >
                <span>{entry.title}</span>
                <small>
                  {entry.own ? t('Для ', 'For ') : t('От ', 'From ')}
                  {name(entry.pair)}
                  {' · '}
                  {entry.kind === 'like' ? t('Лайк', 'Favourite') : entry.count}
                </small>
              </button>
            ))}
          </>
        ))
      )}
    </div>
  )
}
