import { Choice } from './Choice'
import { tr, uiLocale } from './uiText.mjs'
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
let moving = null
export function transition(method, value) {
  // The initial account query and a host event can both report the same change.
  // Keep the lock until the document reloads, or release it for a failed save.
  if (moving) return moving
  moving = leaveProfile(method, value).catch((error) => {
    moving = null
    throw error
  })
  return moving
}
function detachProfile() {
  // Stop pending publication timers before revoking external views.
  // Page teardown alone cannot guarantee delivery of a final IPC request.
  window.dispatchEvent(new Event('media-detach'))
  return Promise.allSettled([
    call('obsStop'),
    call('widgetNow', null),
    call('presence', null),
    call('overlay', false),
    call('remote', null),
    call('hotkeys', {}),
    call('window', 'exitFullscreen'),
  ])
}
async function leaveProfile(method, value) {
  engine.pause()
  window.dispatchEvent(new Event('checkpoint'))
  // With no method the account or device session has already changed. Hide
  // external controls even if the outgoing profile needs a save retry.
  const detached = method ? null : detachProfile()
  await writer.flush()
  // Keep late audio callbacks from overwriting the newly imported position.
  writer.hold()
  try {
    if (method) await call(method, value)
  } catch (e) {
    await writer.resume()
    throw e
  }
  await (detached ?? detachProfile())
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
    <Modal title={tr("Профили")} close={close}>
      <div className="people">
        <p>{profile.online ? tr("Вход через Яндекс · ") + profile.name : tr("На этом компьютере")}</p>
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
              placeholder={tr("Название профиля")}
              aria-label={tr("Название профиля")}
              maxLength={36}
              value={name}
              onChange={(e) => set(e.target.value)}
            />
            <Button icon={Plus} type="submit" disabled={!name.trim() || busy || duplicate}>{tr("Создать")}</Button>
          </form>
        )}
        {error && <small role="alert">{tr(error)}</small>}
        {duplicate && <small role="alert">{tr("Это имя уже занято")}</small>}
        <p>{tr("Локальные профили доступны всем пользователям этого сеанса Windows. У каждого своя главная, история и очередь. Файлы и настройки устройства общие.")}</p>
        <div className="hrow">
          {profile.online ? (
            <Button onClick={() => call('logout').catch(fail)} icon={LogOut}>{tr("Выйти из Яндекса")}</Button>
          ) : (
            <Button primary onClick={login} icon={UserRound}>{tr("Войти через Яндекс")}</Button>
          )}
          <Button onClick={transfer} icon={ArrowDownToLine}>{tr("Перенос")}</Button>
        </div>
        <small>{tr("Для облака Luma потребуется приглашение. Локальная библиотека работает без сети.")}</small>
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
    <Modal title={tr("Перенос из nosociety")} close={() => submit(true)}>
      <div className="transfer">
        <div className="section">
          <span>{tr("В профиль ")}<b>{profile.name}</b>
          </span>
          <button className="link" disabled={busy} onClick={profiles}>{tr("Сменить профиль")}</button>
        </div>
        <p>{tr("Исходные данные останутся в nosociety. Отмеченные категории можно перенести один раз. Остальные останутся в настройках.")}</p>
        {Object.entries(profile.groups).map(([k, n]) => (
          <label key={k} className="field">
            <input type="checkbox" checked={groups.includes(k)} onChange={() => select(toggle(groups, k))} />
            <span className="grow">
              {k === 'queue' && existing ? tr("Заменить текущую очередь и позицию") : tr(names[k])}
            </span>
            <small>{n.toLocaleString(uiLocale())}</small>
          </label>
        ))}
        {!!legacy.length && (
          <>
            <label className="field">{tr("Файлы · ")}{legacy.length}
              <Choice value={mode} onChange={(e) => setMode(e.target.value)}>
                <option value="later">{tr("Оставить без владельца")}</option>
                <option value="all">{tr("Назначить все мне")}</option>
                <option value="some">{tr("Выбрать файлы")}</option>
              </Choice>
            </label>
            {mode === 'some' && (
              <div className="chooseFiles">
                <input placeholder={tr("Найти трек")} value={query} onChange={(e) => filter(e.target.value)} />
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
                {choices.length > limit && <button onClick={() => more(limit + 60)}>{tr("Показать ещё")}</button>}
              </div>
            )}
            <small>{tr("Владелец для синхронизации ·")}{' '}
              {mode === 'later'
                ? tr("не выбран")
                : profile.name + ' (' + (mode === 'all' ? legacy.length : chosen.length) + ')'}{tr(". На устройстве файлы доступны всем. Отправка в облако включается отдельно.")}</small>
          </>
        )}
        {!Object.keys(profile.groups).length && !legacy.length && <p>{tr("Нет данных для переноса.")}</p>}
        {error && <p role="alert">{tr(error)}</p>}
        <div className="hrow">
          <Button disabled={busy} onClick={() => submit(true)}>{tr("Решить позже")}</Button>
          <Button disabled={!canImport || busy} primary onClick={() => submit(false)}>
            {busy ? tr("Сохранение…") : tr("Перенести выбранное")}
          </Button>
        </div>
      </div>
    </Modal>
  )
}

export function Sharing({ list, cloudOnly, close, toggle }) {
  return (
    <Modal title={tr("Доступ к плейлисту")} close={close}>
      <div className="people">
        <h3>{list.title}</h3>
        <p>
          {list.shared
            ? tr("Другие профили смогут сохранить уже сделанные копии.")
            : tr("Другие профили на этом компьютере смогут слушать плейлист и сохранить личную копию. Менять оригинал можете только вы. При закрытии доступа копии останутся.")}
        </p>
        {cloudOnly > 0 && (
          <p role="status">{tr("Без локальной копии · ")}{cloudOnly}. {tr("Эти записи смогут слушать только профили со своей копией файла.")}</p>
        )}
        <Button primary icon={list.shared ? LockKeyhole : Share2} onClick={toggle}>
          {list.shared ? tr("Закрыть доступ") : tr("Открыть доступ")}
        </Button>
      </div>
    </Modal>
  )
}
