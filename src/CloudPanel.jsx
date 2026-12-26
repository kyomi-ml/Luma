import { useState, useRef, useEffect } from 'react'
import { Cloud, RefreshCw, Play, Download, Pause, SkipBack, SkipForward } from 'lucide-react'
import { Button, IconButton, Switch } from './panels'
import { call } from './player'
import { writer } from './storage.mjs'
import './cloud.css'

const rpc = (op, data = {}) => call('cloud', { op, ...data })
const toTrack = (t) => ({
  id: 'personal-' + t.id,
  file: 'cloud-' + t.id,
  digest: t.id,
  title: t.title,
  artist: t.artist,
  seconds: t.seconds,
  format: 'Личное облако',
})
const asTrack = (t) => (t.fileId ? toTrack({ ...t, id: t.fileId }) : t)
function pack(t, available, owned) {
  const row = {
    id: String(t.id),
    title: t.title || 'Без названия',
    artist: t.artist || '',
    seconds: t.seconds || 0,
  }
  if (!t.file) return row
  if (!available.has(t.digest) || (!owned.has(t.file) && t.file !== 'cloud-' + t.digest))
    throw Error(
      'В очереди или плейлисте есть файлы, которых нет в вашем облаке. Загрузите их или уберите из списка.',
    )
  return { ...row, fileId: t.digest }
}

export function usePersonalCloud({ account, p, files, settings, change, lists, setLists, saveList, notice }) {
  const [info, setInfo] = useState(null)
  const [remote, setRemote] = useState([])
  const [local, setLocal] = useState([])
  const [copies, setCopies] = useState([])
  const [snapshot, setSnapshot] = useState(null)
  const [connected, setConnected] = useState(false)
  const [busy, progress] = useState('')
  const [problem, warn] = useState('')
  const [auth, setAuth] = useState(null)
  const [ready, setReady] = useState(false)
  const [deviceId, setDeviceId] = useState('')
  const [syncLists, setSyncLists] = useState(false)
  const [listReport, setListReport] = useState('')
  const [fileReport, setFileReport] = useState('')
  const changingConsent = useRef(false)
  const activeProfile = useRef(null)
  activeProfile.current = account?.uid
  const activeLists = useRef(lists)
  activeLists.current = lists
  const task = useRef(null)
  const player = useRef(p)
  player.current = p
  const auto = settings.personalAuto === true
  const receive = settings.personalRemote === true
  const follow = settings.personalList || ''
  const paused = !!account?.offline || !!settings.privateMode
  const stop = () => {
    if (task.current) task.current.cancelled = true
    rpc('cancel').catch(() => {})
  }
  async function run(label, fn, automatic = false) {
    if (task.current) return
    const action = (task.current = { cancelled: false, automatic })
    progress(label)
    warn('')
    try {
      await fn(action)
      if (!action.cancelled && !automatic) notice('Облако · ' + label + ' — готово')
    } catch (e) {
      if (action.cancelled) return
      warn(e.message)
      try {
        const status = await rpc('status')
        if (!action.cancelled) applyStatus(status)
      } catch {}
    } finally {
      if (task.current === action) {
        task.current = null
        progress('')
      }
    }
  }
  function applyStatus(status) {
    if (activeProfile.current !== account?.uid) return
    setConnected(status.connected)
    setDeviceId(status.deviceId || '')
    setSyncLists(status.playlistEnabled === true)
    setRemote(status.cached || [])
    setLocal(status.local)
  }
  async function refresh() {
    const me = await rpc('info')
    const [media, state, backups] = await Promise.all([rpc('files'), rpc('state'), rpc('copies')])
    const status = await rpc('status')
    if (activeProfile.current !== account?.uid || status.deviceId !== me.deviceId)
      throw Error('Профиль изменился. Обновите облако.')
    setInfo(me)
    setSnapshot(state)
    setCopies(backups.backups)
    applyStatus(status)
    return { files: media.files, state }
  }
  async function toggleLists(enabled) {
    if (changingConsent.current) return
    changingConsent.current = true
    if (!enabled && task.current?.automatic) stop()
    try {
      await rpc('playlistConsent', { enabled, deviceId })
      if (activeProfile.current !== account?.uid) return
      setSyncLists(enabled)
      setListReport('')
      warn('')
    } catch (error) {
      warn(error.message)
    } finally {
      changingConsent.current = false
    }
  }
  async function exchange(job) {
    await writer.flush()
    if (job.cancelled) return
    progress('Обмен плейлистами')
    const result = await rpc('syncPlaylists', { deviceId })
    if (job.cancelled || activeProfile.current !== account?.uid) return
    const { incoming, snapshot, skipped, sent, conflicts } = result
    setSnapshot(snapshot)
    if (activeLists.current !== lists) return
    if (incoming.length) {
      const additions = incoming.map((list) => ({
        ...list,
        kind: 'list',
        folder: '',
        pinned: false,
        shared: false,
        tracks: list.tracks.map(asTrack),
      }))
      setLists((current) => (current === lists ? [...additions, ...current] : current))
    }
    const time = new Date().toLocaleTimeString('ru', { hour: '2-digit', minute: '2-digit' })
    setListReport(
      time +
        ' · отправлено ' +
        sent +
        ' · получено ' +
        incoming.length +
        (conflicts ? ' · версий с совпадающими названиями или ключами ' + conflicts : '') +
        (skipped ? ' · пропущено ' + skipped + '. Проверьте владельцев, загрузку файлов и названия.' : ''),
    )
  }
  async function upload(job) {
    await writer.flush()
    if (job.cancelled) return
    const owned = new Set(await rpc('owned'))
    const records = files.filter((t) => owned.has(t.file))
    if (job.cancelled) return
    const { files: existing } = await rpc('files')
    const known = new Set(existing.map((t) => t.id))
    let checked = 0,
      sent = 0,
      skipped = 0
    const errors = []
    for (const t of records) {
      if (job.cancelled) break
      checked++
      if (known.has(t.digest)) continue
      if (job.automatic && !/^[a-f0-9]{64}$/.test(t.digest)) {
        skipped++
        continue
      }
      progress('Отправка · проверено ' + checked + ' / ' + records.length + ' · отправлено ' + sent)
      try {
        const { id } = await rpc('upload', {
          key: t.file,
          digest: t.digest,
          title: t.title,
          artist: t.artist,
          seconds: t.seconds,
        })
        known.add(id)
        sent++
      } catch (e) {
        errors.push(e.message)
        if (errors.length >= 3) break
      }
    }
    if (activeProfile.current !== account?.uid) return
    setFileReport(
      'Мои файлы · проверено ' +
        checked +
        ' / ' +
        records.length +
        ' · отправлено ' +
        sent +
        (skipped ? ' · требуется пересканировать ' + skipped : '') +
        (errors.length ? ' · ошибок ' + errors.length : ''),
    )
    if (job.cancelled) return
    if (sent || !job.automatic) await refresh()
    if (errors.length) throw Error('Не всё отправлено. ' + errors[0])
    if (!records.length && !job.automatic) throw Error('Нет файлов, добавленных этим профилем.')
  }
  async function download(rows, job) {
    const ids = new Set((await rpc('status')).local)
    let count = 0
    for (const t of rows) {
      if (job.cancelled) break
      count++
      if (ids.has(t.id)) continue
      progress('На устройство · ' + count + ' / ' + rows.length)
      await rpc('download', { id: t.id, type: t.type, size: t.size })
      ids.add(t.id)
      setLocal([...ids])
    }
  }
  useEffect(() => {
    setReady(false)
    setConnected(false)
    setDeviceId('')
    setSyncLists(false)
    setInfo(null)
    setSnapshot(null)
    setRemote([])
    setLocal([])
    setCopies([])
    setAuth(null)
    setListReport('')
    setFileReport('')
    warn('')
    if (!account?.uid) return
    let live = true
    rpc('status')
      .then(async (status) => {
        if (!live) return
        applyStatus(status)
        if (status.connected && !account.offline) await refresh()
      })
      .catch(() => {
        if (live) warn('Сервер недоступен. Сохранённые записи можно слушать без сети.')
      })
      .finally(() => {
        if (live) setReady(true)
      })
    return () => {
      live = false
      if (task.current) stop()
    }
  }, [account?.uid, account?.offline])
  useEffect(() => {
    if (paused && task.current?.automatic) stop()
    if (!ready || !connected || paused || (!auto && !follow && !syncLists)) return
    let timer
    const synchronize = async () => {
      clearTimeout(timer)
      if (!navigator.onLine) return
      if (task.current || changingConsent.current) {
        timer = setTimeout(synchronize, 3000)
        return
      }
      await run(
        'Обновление файлов и плейлистов',
        async (job) => {
          const failures = []
          const attempt = async (operation) => {
            if (job.cancelled) return
            try {
              await operation()
            } catch (error) {
              failures.push(error.message)
            }
          }
          if (auto) await attempt(() => upload(job))
          if (syncLists) await attempt(() => exchange(job))
          if (follow)
            await attempt(async () => {
              const update = await refresh()
              const list = update.state.data.playlists.find((l) => l.id === follow)
              if (!list) throw Error('Плейлист больше не доступен. Локальные копии сохранены.')
              const ids = new Set(list.tracks.map((t) => t.fileId))
              await download(
                update.files.filter((t) => ids.has(t.id)),
                job,
              )
            })
          if (failures.length) throw Error([...new Set(failures)].join(' '))
        },
        true,
      )
    }
    timer = setTimeout(synchronize, 2200)
    const repeat = setInterval(synchronize, 300000)
    window.addEventListener('online', synchronize)
    return () => {
      clearTimeout(timer)
      clearInterval(repeat)
      window.removeEventListener('online', synchronize)
    }
  }, [ready, account?.uid, connected, deviceId, auto, files, follow, paused, syncLists, syncLists && lists])
  useEffect(() => {
    if (!connected || !receive) return
    let live = true
    let timer
    let backoff = 4500
    const check = async () => {
      try {
        const { commands } = await rpc('commands')
        if (!live) return
        for (const c of commands) {
          const current = player.current
          if (c.action === 'next' || c.action === 'previous') current.step(c.action === 'next' ? 1 : -1)
          if (
            (c.action === 'play' && !current.playing && !current.loading) ||
            (c.action === 'pause' && (current.playing || current.loading))
          )
            await current.toggle()
        }
        backoff = 4500
      } catch {
        backoff = Math.min(60000, backoff * 2)
      }
      if (live) timer = setTimeout(check, backoff)
    }
    check()
    return () => {
      live = false
      clearTimeout(timer)
    }
  }, [connected, receive, account?.uid])
  async function publish() {
    if (!snapshot) return
    const owned = new Set(await rpc('owned'))
    const available = new Set(remote.filter((t) => !t.localOnly).map((t) => t.id))
    const convert = (t) => pack(t, available, owned)
    const data = {
      playlists: lists.map((l) => ({ id: String(l.id), title: l.title, tracks: l.tracks.map(convert) })),
      queue: p.queue.map(convert),
      position: Math.max(0, p.index),
      time: p.elapsed || 0,
    }
    await rpc('save', { revision: snapshot.revision, data })
    await refresh()
  }
  async function confirm(invite) {
    const result = await rpc('poll', { confirm: auth.state !== 'pending', invite: invite.trim() })
    if (result.state === 'ready') {
      setAuth(null)
      setConnected(true)
      await refresh()
    } else if (result.state === 'pending') throw Error('Подтвердите шестизначный код в браузере.')
    else setAuth(result)
  }
  return {
    account,
    connected,
    info,
    remote,
    local,
    copies,
    snapshot,
    run,
    busy,
    problem,
    stop,
    refresh,
    async remove(id) {
      await rpc('remove', { id })
      const status = await rpc('status')
      setLocal(status.local)
      setRemote(status.cached)
    },
    upload,
    fileReport,
    listReport,
    syncLists,
    toggleLists,
    paused,
    publish,
    download,
    auto,
    follow,
    receive,
    auth,
    setAuth,
    confirm,
    change,
    saveList,
    p,
  }
}

export function CloudPanel({ cloud: c }) {
  const [name, rename] = useState('Мой ПК')
  const [invite, setInvite] = useState('')
  const [query, filter] = useState('')
  const [limit, more] = useState(25)
  const [confirm, ask] = useState('')
  const [offline, onlyLocal] = useState(false)
  const { account, connected, info, snapshot, change, busy, auth, local } = c
  const cached = new Set(local)
  const rows = c.remote.filter(
    (t) =>
      (!offline || cached.has(t.id)) &&
      (t.artist + ' ' + t.title).toLowerCase().includes(query.toLowerCase()),
  )
  const danger = (key, label, action) => (
    <button
      type="button"
      className="link"
      disabled={!!busy}
      onClick={() => {
        if (confirm === key) {
          ask('')
          action()
        } else ask(key)
      }}
      onBlur={() => ask('')}
    >
      {confirm === key ? 'Подтвердить' : label}
    </button>
  )
  const mutate = (label, op, data) =>
    c.run(label, async () => {
      await rpc(op, data)
      await c.refresh()
    })
  return (
    <section className="personalCloud">
      <h3>
        <Cloud size={18} /> Облако noctlume
      </h3>
      <p>Личные записи и плейлисты между компьютерами. Доступ по приглашению через Яндекс ID.</p>
      {!account && <small>Сначала войдите в Яндекс в этом профиле.</small>}
      {account && !connected && (
        <>
          {!auth ? (
            <>
              <label className="field">
                Имя устройства
                <input maxLength={60} value={name} onChange={(e) => rename(e.target.value)} />
              </label>
              <Button
                disabled={!!busy}
                onClick={() =>
                  c.run('Вход через Яндекс', async () =>
                    c.setAuth({ ...(await rpc('start', { name })), state: 'pending' }),
                  )
                }
              >
                Подключить через Яндекс ID
              </Button>
            </>
          ) : (
            <>
              {auth.state === 'pending' ? (
                <p>
                  После входа через Яндекс введите в браузере код{' '}
                  <strong className="pin">{auth.userCode}</strong>
                </p>
              ) : (
                <p>Подключить профиль «{auth.name}» на этом ПК?</p>
              )}
              {auth.state === 'invite' && (
                <label className="field">
                  Приглашение
                  <input
                    autoComplete="off"
                    type="password"
                    maxLength={128}
                    value={invite}
                    onChange={(e) => setInvite(e.target.value)}
                  />
                </label>
              )}
              <div className="hrow actions">
                <Button
                  disabled={!!busy}
                  onClick={() =>
                    c.run('Проверка входа', async () => {
                      await c.confirm(invite)
                      setInvite('')
                    })
                  }
                >
                  {auth.state === 'pending' ? 'Я ввёл код' : 'Подтвердить'}
                </Button>
                <Button
                  disabled={!!busy}
                  onClick={() => {
                    c.setAuth(null)
                    setInvite('')
                  }}
                >
                  Отмена
                </Button>
              </div>
            </>
          )}
        </>
      )}
      {c.problem && <p role="alert">{c.problem}</p>}
      {busy && (
        <div className="field" role="status">
          {busy}
          {/Отправка|устройство|файлов|Обмен плейлистами/.test(busy) && (
            <button className="link" onClick={c.stop}>
              Остановить
            </button>
          )}
        </div>
      )}
      {connected && (
        <>
          <div className="field">
            <span>
              {c.remote.filter((t) => !t.localOnly).length} в облаке · {local.length} на ПК
            </span>
            <IconButton
              title="Обновить облако"
              icon={RefreshCw}
              disabled={!!busy}
              onClick={() => c.run('Обновление', c.refresh)}
            />
          </div>
          <Switch
            label="Отправлять все мои файлы автоматически"
            value={c.auto}
            onChange={(value) => {
              if (!value) c.stop()
              change({ personalAuto: value })
            }}
          />
          <p>
            Отправляются только добавленные вами записи из «Моих файлов». Убедитесь, что у вас есть права на
            их хранение в облаке.
          </p>
          {c.fileReport && <p role="status">{c.fileReport}</p>}
          <Button disabled={!!busy} onClick={() => c.run('Передача файлов', c.upload)}>
            Загрузить мои файлы или продолжить
          </Button>
          <Switch
            label="Обмениваться личными плейлистами на этом ПК"
            value={c.syncLists}
            onChange={c.toggleLists}
          />
          <p>
            Новые и изменённые плейлисты добавляются отдельными версиями. Общие списки пропускаются. Личные
            файлы должны быть в облаке. Очередь и позиция сохраняются вручную.
          </p>
          {c.paused && (c.auto || c.syncLists || c.follow) && (
            <p role="status">Автоматический обмен приостановлен в приватном режиме и без сети.</p>
          )}
          {c.listReport && <p role="status">{c.listReport}</p>}
        </>
      )}
      {account && !!c.remote.length && (
        <details>
          <summary>Записи и офлайн-копии · {c.remote.length}</summary>
          <input
            type="search"
            aria-label="Найти в облаке"
            placeholder="Название или исполнитель"
            value={query}
            onChange={(e) => {
              filter(e.target.value)
              more(25)
            }}
          />
          <Switch label="Только на этом компьютере" value={offline} onChange={onlyLocal} />
          {rows.slice(0, limit).map((t, i) => (
            <div className="field" key={t.id}>
              <IconButton
                title={'Слушать · ' + t.title}
                icon={Play}
                onClick={() => c.p.play(rows.map(toTrack), i)}
              />
              <span className="grow truncate">
                {t.title}
                <small>
                  {t.artist} · {(t.size / 1048576).toFixed(1)} МБ
                </small>
              </span>
              {cached.has(t.id) ? (
                danger('disk' + t.id, 'Убрать с ПК', () =>
                  c.run('Удаление копии', async () => {
                    await c.remove(t.id)
                  }),
                )
              ) : (
                <IconButton
                  disabled={!!busy || !connected}
                  title="Сохранить на ПК"
                  icon={Download}
                  onClick={() => c.run('На устройство', (job) => c.download([t], job))}
                />
              )}
              {connected &&
                !t.localOnly &&
                danger(t.id, 'Удалить из облака', () =>
                  mutate('Удаление из облака', 'archive', { id: t.id }),
                )}
            </div>
          ))}
          {rows.length > limit && (
            <button className="link" onClick={() => more(limit + 25)}>
              Ещё записи
            </button>
          )}
        </details>
      )}
      {connected && snapshot && (
        <>
          <details>
            <summary>Плейлисты и очередь · версия {snapshot.revision}</summary>
            <p>
              Отправка заменит списки и позицию на сервере. Сохраните копию текущей версии перед заменой.
              Файлы должны быть загружены заранее.
            </p>
            <div className="field">
              {danger('save', 'Отправить списки и очередь', () => c.run('Сохранение списков', c.publish))}
              <button
                className="link"
                disabled={!snapshot.data.queue.length}
                onClick={() =>
                  c.p.play(
                    snapshot.data.queue.map(asTrack),
                    snapshot.data.position,
                    false,
                    false,
                    snapshot.data.time,
                  )
                }
              >
                Продолжить очередь
              </button>
            </div>
            {snapshot.data.playlists.map((l) => (
              <div key={l.id} className="field">
                <span className="truncate">
                  {l.title} · {l.tracks.length}
                </span>
                <Button onClick={() => c.saveList(l.title + ' · копия', l.tracks.map(asTrack))}>
                  Копировать
                </Button>
              </div>
            ))}
            <label className="field">
              Обновлять офлайн
              <select value={c.follow} onChange={(e) => change({ personalList: e.target.value })}>
                <option value="">Не загружать</option>
                {snapshot.data.playlists.map((l) => (
                  <option key={l.id} value={l.id}>
                    {l.title}
                  </option>
                ))}
              </select>
            </label>
            <small>Сохраняются только личные аудиофайлы. Позиции из каталога требуют подключения.</small>
          </details>
          <details>
            <summary>Резервные копии облака · {c.copies.length}</summary>
            <Button disabled={!!busy} onClick={() => mutate('Создание копии', 'backup')}>
              Создать копию
            </Button>
            {c.copies.map((b) => (
              <div className="field" key={b.id}>
                <span>
                  {new Date(b.createdAt).toLocaleString('ru')} · v{b.revision}
                </span>
                {danger('restore' + b.id, 'Восстановить', () =>
                  mutate('Восстановление', 'restore', { id: b.id, revision: snapshot.revision }),
                )}
                {danger('del' + b.id, 'Удалить', () => mutate('Удаление копии', 'deleteCopy', { id: b.id }))}
              </div>
            ))}
          </details>
        </>
      )}
      {connected && info && (
        <details>
          <summary>Устройства · {info.devices.length}</summary>
          <Switch
            label="Принимать команды на этом ПК"
            value={c.receive}
            onChange={(personalRemote) => change({ personalRemote })}
          />
          {info.devices.map((d) => (
            <div key={d.id} className="field">
              <span className="grow truncate">
                {d.name}
                {d.id === info.deviceId ? ' · этот ПК' : ''}
              </span>
              {d.id !== info.deviceId &&
                [
                  ['previous', 'Назад', SkipBack],
                  ['play', 'Играть', Play],
                  ['pause', 'Пауза', Pause],
                  ['next', 'Далее', SkipForward],
                ].map(([action, title, Icon]) => (
                  <IconButton
                    key={action}
                    icon={Icon}
                    disabled={!!busy}
                    title={title + ' · ' + d.name}
                    onClick={() => c.run('Отправка команды', () => rpc('command', { id: d.id, action }))}
                  />
                ))}
              {danger('revoke' + d.id, 'Отключить', () =>
                c.run('Отзыв доступа', async () => {
                  const { self } = await rpc('revoke', { id: d.id })
                  if (self) location.reload()
                  else await c.refresh()
                }),
              )}
            </div>
          ))}
        </details>
      )}
    </section>
  )
}
