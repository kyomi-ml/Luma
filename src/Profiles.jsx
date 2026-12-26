import { useMemo, useState } from 'react'
import { Check, LogOut, UserRound, Plus, ArrowDownToLine, Share2, LockKeyhole } from 'lucide-react'
import { Modal, Button } from './panels'
import { call, engine } from './player'
import { writer } from './storage.mjs'

const names = {
  history: 'История',
  statistics: 'Статистика',
  queue: 'Очередь и позиция',
  collections: 'Коллекции и подписки',
  preferences: 'Звук и настройки',
  versions: 'Мои версии',
}
export function pending(profile, files) {
  if (profile.deferred) return false
  if (Object.keys(profile.groups).length) return true
  if (!profile.unowned.length) return false
  const ids = new Set(profile.unowned)
  return files.some((t) => ids.has(t.file))
}
export async function transition(method, value) {
  engine.pause()
  window.dispatchEvent(new Event('checkpoint'))
  await writer.flush()
  // Keep late audio callbacks from overwriting the newly imported position.
  writer.hold()
  try {
    if (method) await call(method, value)
  } catch (e) {
    await writer.resume()
    throw e
  }
  await Promise.allSettled([
    call('overlay', false),
    call('remote', null),
    call('hotkeys', {}),
    call('window', 'exitFullscreen'),
  ])
  window.location.reload()
}
export function Profiles({ profile, close, login, transfer, fail }) {
  const [name, set] = useState('')
  const [busy, wait] = useState(false)
  const [error, setError] = useState('')
  const duplicate = profile.people.some((person) => person.name.toLowerCase() === name.trim().toLowerCase())
  const select = async (id) => {
    wait(true)
    try {
      await transition('chooseLocal', id)
    } catch (e) {
      setError(e.message)
      wait(false)
    }
  }
  return (
    <Modal title="Профили" close={close}>
      <div className="people">
        <p>{profile.online ? 'Вход через Яндекс · ' + profile.name : 'На этом компьютере'}</p>
        {!profile.online &&
          profile.people.map((person) => (
            <button
              key={person.id}
              disabled={busy || person.id === profile.owner}
              onClick={() => select(person.id)}
            >
              <UserRound />
              <strong className="grow">{person.name}</strong>
              {person.id === profile.owner && <Check />}
            </button>
          ))}
        {!profile.online && (
          <form
            className="hrow"
            onSubmit={(e) => {
              e.preventDefault()
              if (name.trim() && !duplicate && !busy) select(name.trim())
            }}
          >
            <input
              className="grow"
              placeholder="Название профиля"
              aria-label="Название профиля"
              maxLength={36}
              value={name}
              onChange={(e) => set(e.target.value)}
            />
            <Button icon={Plus} type="submit" disabled={!name.trim() || busy || duplicate}>
              Создать
            </Button>
          </form>
        )}
        {error && <small role="alert">{error}</small>}
        {duplicate && <small role="alert">Это имя уже занято</small>}
        <p>
          Локальные профили доступны всем пользователям этого сеанса Windows. У каждого своя главная, история
          и очередь. Файлы и настройки устройства общие.
        </p>
        <div className="hrow">
          {profile.online ? (
            <Button onClick={() => call('logout').catch(fail)} icon={LogOut}>
              Выйти из Яндекса
            </Button>
          ) : (
            <Button primary onClick={login} icon={UserRound}>
              Войти через Яндекс
            </Button>
          )}
          <Button onClick={transfer} icon={ArrowDownToLine}>
            Перенос
          </Button>
        </div>
        <small>Для облака noctlume потребуется приглашение. Локальная библиотека работает без сети.</small>
      </div>
    </Modal>
  )
}

export function Transfer({ profile, files, queue, close, profiles }) {
  const existing = queue.length > 0
  const legacy = useMemo(() => {
    const pendingFiles = new Set(profile.unowned)
    return files.filter((t) => pendingFiles.has(t.file))
  }, [files, profile.unowned])
  const [groups, select] = useState(() =>
    Object.keys(profile.groups).filter((k) => k !== 'queue' || !existing),
  )
  const [mode, setMode] = useState('later')
  const [chosen, setChosen] = useState([])
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [query, filter] = useState('')
  const [limit, more] = useState(60)
  const choices = useMemo(() => {
    const key = query.trim().toLowerCase()
    return !key ? legacy : legacy.filter((t) => (t.title + ' ' + t.artist).toLowerCase().includes(key))
  }, [legacy, query])
  const toggle = (list, key) => (list.includes(key) ? list.filter((k) => k !== key) : [...list, key])
  async function submit(skip) {
    if (busy) return
    setBusy(true)
    try {
      if (skip) {
        await call('deferImport')
        close()
        return
      }
      await transition('importSelected', {
        groups,
        replace: existing && groups.includes('queue'),
        files: mode === 'all' ? true : mode === 'some' ? chosen : false,
      })
    } catch (e) {
      setError(e.message)
      setBusy(false)
    }
  }
  const canImport = groups.length > 0 || mode === 'all' || (mode === 'some' && chosen.length)
  return (
    <Modal title="Перенос из nosociety" close={() => submit(true)}>
      <div className="transfer">
        <div className="section">
          <span>
            В профиль <b>{profile.name}</b>
          </span>
          <button className="link" disabled={busy} onClick={profiles}>
            Сменить профиль
          </button>
        </div>
        <p>
          Исходные данные останутся в nosociety. Отмеченные категории можно перенести один раз. Остальные
          останутся в настройках.
        </p>
        {Object.entries(profile.groups).map(([k, n]) => (
          <label key={k} className="field">
            <input type="checkbox" checked={groups.includes(k)} onChange={() => select(toggle(groups, k))} />
            <span className="grow">
              {k === 'queue' && existing ? 'Заменить текущую очередь и позицию' : names[k]}
            </span>
            <small>{n.toLocaleString('ru')}</small>
          </label>
        ))}
        {!!legacy.length && (
          <>
            <label className="field">
              Файлы · {legacy.length}
              <select value={mode} onChange={(e) => setMode(e.target.value)}>
                <option value="later">Оставить без владельца</option>
                <option value="all">Назначить все мне</option>
                <option value="some">Выбрать файлы</option>
              </select>
            </label>
            {mode === 'some' && (
              <div className="chooseFiles">
                <input placeholder="Найти трек" value={query} onChange={(e) => filter(e.target.value)} />
                {choices.slice(0, limit).map((t) => (
                  <label key={t.file}>
                    <input
                      type="checkbox"
                      checked={chosen.includes(t.file)}
                      onChange={() => setChosen(toggle(chosen, t.file))}
                    />
                    {t.title} · {t.artist}
                  </label>
                ))}
                {choices.length > limit && <button onClick={() => more(limit + 60)}>Показать ещё</button>}
              </div>
            )}
            <small>
              Владелец для синхронизации ·{' '}
              {mode === 'later'
                ? 'не выбран'
                : profile.name + ' (' + (mode === 'all' ? legacy.length : chosen.length) + ')'}
              . На устройстве файлы доступны всем. Отправка в облако включается отдельно.
            </small>
          </>
        )}
        {!Object.keys(profile.groups).length && !legacy.length && <p>Нет данных для переноса.</p>}
        {error && <p role="alert">{error}</p>}
        <div className="hrow">
          <Button disabled={busy} onClick={() => submit(true)}>
            Решить позже
          </Button>
          <Button disabled={!canImport || busy} primary onClick={() => submit(false)}>
            {busy ? 'Сохранение…' : 'Перенести выбранное'}
          </Button>
        </div>
      </div>
    </Modal>
  )
}

export function Sharing({ list, close, toggle }) {
  return (
    <Modal title="Доступ к плейлисту" close={close}>
      <div className="people">
        <h3>{list.title}</h3>
        <p>
          {list.shared
            ? 'Другие профили смогут сохранить уже сделанные копии.'
            : 'Другие профили на этом компьютере смогут слушать плейлист и сохранить личную копию. Менять оригинал можете только вы. При закрытии доступа копии останутся.'}
        </p>
        <Button primary icon={list.shared ? LockKeyhole : Share2} onClick={toggle}>
          {list.shared ? 'Закрыть доступ' : 'Открыть доступ'}
        </Button>
      </div>
    </Modal>
  )
}
