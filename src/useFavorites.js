import { useEffect, useMemo, useRef, useState } from 'react'
import { call, saved } from './player'
import { tr } from './uiText.mjs'
import { favoriteOrder, setFavorite } from './favoriteOrder.mjs'

const validId = /^(?:\d{1,18}|[a-f\d-]{36})$/i
export function useFavorites({ account, retry, notice, oldestFirst }) {
  const [local, setLocal] = saved('likes', [])
  const [remote, setRemote] = useState([])
  const [pending, setPending] = useState([])
  const [failure, setFailure] = useState(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const writes = useRef(new Map())
  const lastChange = useRef()
  const active = useRef(null)
  const uid = account?.uid
  const owner = useRef(uid)
  owner.current = uid
  useEffect(() => {
    setRemote([])
    setFailure(null)
    setPending([])
    writes.current.clear()
    lastChange.current = null
  }, [uid])
  function stop() {
    const current = active.current
    if (!current) return
    active.current = null
    call('cancelFavorites', current.ticket).catch(() => {})
    setBusy(false)
  }
  useEffect(() => {
    setError('')
    if (!uid) return
    const session = { ticket: crypto.randomUUID(), changes: new Map() }
    active.current = session
    setBusy(true)
    call('favorites', session.ticket)
      .then(items => {
        if (active.current !== session || owner.current !== uid || !Array.isArray(items)) return
        setRemote(favoriteOrder(items, [], session.changes.values()))
      })
      .catch(e => {
        if (active.current === session) setError(e.message.split('Error: ').at(-1))
      })
      .finally(() => {
        if (active.current === session) {
          active.current = null
          setBusy(false)
        }
      })
    return stop
  }, [uid, retry])
  const favorites = useMemo(() => favoriteOrder(remote, local, pending, oldestFirst),
    [remote, local, pending, oldestFirst])
  const likedIds = useMemo(() => new Set(favorites.map(t => t.id)), [favorites])
  const liked = (t) => !!t && likedIds.has(t.id)

  async function submit(raw, on) {
    if (!raw?.id || owner.current !== uid || writes.current.has(raw.id)) return
    const track = { ...raw, likedAt: Date.now() }
    setFailure(null)
    const patch = items => setFavorite(items, track, on)
    const change = { track, on }
    lastChange.current = change
    if (!uid || raw.file || !validId.test(raw.id)) {
      setLocal(patch)
    } else {
      writes.current.set(raw.id, change)
      setPending([...writes.current.values()])
      try {
        await call('like', raw.id, on)
        if (owner.current !== uid || writes.current.get(raw.id) !== change) return
        active.current?.changes.set(raw.id, change)
        setRemote(patch)
        if (!on) setLocal(patch)
      } catch {
        if (owner.current === uid && writes.current.get(raw.id) === change && lastChange.current === change) {
          setFailure(change)
          notice(tr('Не удалось изменить лайк') + ' · ' + (raw.title || tr('Трек')))
        }
        return
      } finally {
        if (writes.current.get(raw.id) === change) {
          writes.current.delete(raw.id)
          setPending([...writes.current.values()])
        }
      }
    }
    if (lastChange.current === change) notice(on ? 'Добавлено в «Мне нравится»' : 'Убрано из «Мне нравится»')
  }

  const failed = failure && failure.on !== liked(failure.track) ? failure : null
  return {
    favorites, liked, likedIds, like: track => submit(track, !liked(track)), busy, stop, error, failed,
    repeat: () => { if (failed) return submit(failed.track, failed.on) },
    dismiss: () => setFailure(null),
  }
}
