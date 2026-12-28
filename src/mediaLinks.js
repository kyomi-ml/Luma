import { useEffect, useRef, useState } from 'react'
import { mediaState } from './mediaState.mjs'
import { linkText as say } from './mediaLinksText.mjs'
import { call } from './player'

// Keep a playback anchor, not a stream of progress notifications. A seek,
// rate change, new recording, privacy edit or stalled clock resets the anchor.
function changed(ref, state, p, options, now, heartbeat = Infinity) {
  const signature = [
    p.playId,
    state.mediaKey,
    state.status,
    state.private,
    state.title,
    state.artist,
    state.duration,
    state.rate,
    ...options,
  ]
  const old = ref.current
  const fresh = !old || signature.some((value, i) => value !== old.signature[i])
  if (!fresh) {
    if (state.status !== 'playing') return false
    const age = now - old.at
    const expected = old.position + (age * state.rate) / 1000
    if (age < heartbeat && old.seekId === p.seekId && Math.abs(state.position - expected) < 1.5) return false
  }
  ref.current = { signature, seekId: p.seekId, position: state.position, at: now }
  return fresh ? 'immediate' : 'progress'
}

function useDiscord(p, settings, state) {
  const [status, setStatus] = useState('')
  const anchor = useRef(null)
  const version = useRef(0)
  const deferred = useRef()
  const detached = useRef(false)
  useEffect(() => {
    const reset = (event) => {
      version.current++
      anchor.current = null
      clearTimeout(deferred.current)
      if (event?.type === 'media-detach') detached.current = true
      if (!detached.current) call('presence', null).catch(() => {})
    }
    window.addEventListener('pagehide', reset)
    window.addEventListener('media-detach', reset)
    const off = window.music.events?.((event) => {
      if (event === 'service-down' || event === 'service-ready') anchor.current = null
      if (event === 'request-close') {
        // A final state write can rerender the app while exit is pending.
        // Keep the anchor so that render cannot republish the old status.
        const previous = anchor.current
        reset()
        anchor.current = previous
      }
    })
    return () => {
      off?.()
      window.removeEventListener('pagehide', reset)
      window.removeEventListener('media-detach', reset)
      reset()
    }
  }, [])
  useEffect(() => {
    if (detached.current) return
    const enabled = settings.discord === true && !state.private
    const invalid = enabled && !/^\d{17,20}$/.test(settings.clientId)
    const id = enabled && !invalid ? settings.clientId : null
    const artist = settings.discordArtist !== false
    const cover = settings.discordCover === true
    const now = performance.now()
    const reason = changed(
      anchor,
      id ? state : {},
      id ? p : {},
      [id, invalid, artist, cover, cover && state.cover],
      now,
    )
    if (!reason) return
    clearTimeout(deferred.current)
    const serial = ++version.current
    const active = id && state.status === 'playing' && state.title
    const end = (state.duration - state.position) / state.rate
    const payload = active
      ? {
          title: state.title,
          ...(artist && state.artist && { artist: state.artist }),
          ...(cover && state.cover && { cover: state.cover }),
          ...(end > 0 && { end: Math.round(Date.now() / 1000 + end) }),
        }
      : null
    async function send() {
      try {
        await call('presence', id, payload)
        if (serial === version.current)
          setStatus(
            invalid ? 'Проверьте Application ID' : id ? (active ? 'Статус передан' : 'Ожидание музыки') : '',
          )
      } catch {
        if (serial === version.current) setStatus('Проверьте Discord и Application ID')
      }
    }
    if (reason === 'progress') deferred.current = setTimeout(send, 180)
    else send()
  })
  return status
}

function useObs(p, settings, state, notice) {
  const [obs, setObs] = useState(null)
  const owner = useRef(null)
  const anchor = useRef(null)
  function stop(unmount = false) {
    const current = owner.current
    if (!current) return
    owner.current = null
    anchor.current = null
    if (!unmount) setObs(null)
    call('obsStop', current.session).catch(() => {})
  }
  async function toggleObs() {
    if (owner.current) return stop()
    if (settings.privateMode) return
    const current = { session: crypto.randomUUID(), sequence: 0 }
    owner.current = current
    setObs({ pending: true })
    try {
      const source = await call('obsStart', current.session)
      if (owner.current !== current) {
        call('obsStop', current.session).catch(() => {})
        return
      }
      if (!source?.url || !source.json) throw Error()
      setObs(source)
    } catch {
      if (owner.current === current) {
        stop()
        notice(say('obsFailed'))
      }
    }
  }
  useEffect(() => {
    const close = () => stop()
    window.addEventListener('pagehide', close)
    window.addEventListener('media-detach', close)
    const off = window.music.events?.((event) => {
      if (event === 'service-down' || event === 'request-close') stop()
    })
    return () => {
      off?.()
      window.removeEventListener('pagehide', close)
      window.removeEventListener('media-detach', close)
      stop(true)
    }
  }, [])
  useEffect(() => {
    if (settings.privateMode) return stop()
    const current = owner.current
    if (!current || !obs?.url || !changed(anchor, state, p, [], performance.now(), 5000)) return
    const { status, title, artist, position, duration, rate } = state
    const payload =
      !state.private && status === 'playing' && title
        ? { status, title, artist, position, duration, rate }
        : null
    const sequence = ++current.sequence
    call('obsUpdate', current.session, sequence, payload)
      .then((ok) => {
        if (!ok) throw Error()
      })
      .catch(() => {
        if (owner.current === current && sequence === current.sequence) {
          stop()
          notice(say('obsFailed'))
        }
      })
  })
  return { obs, toggleObs }
}

export function useMediaLinks(p, settings, notice) {
  const state = mediaState(p, settings)
  const status = useDiscord(p, settings, state)
  const source = useObs(p, settings, state, notice)
  return { status, ...source }
}
