import { useEffect, useRef, useState } from 'react'
import { discordCoverEnabled, mediaLine, mediaState } from './mediaState.mjs'
import { recordingKey, useLyricDocument, useLyricMoment } from './lyricLibrary'
import { linkText as say } from './mediaLinksText.mjs'
import { call } from './player'

// Public Discord application identifier. Desktop RPC uses no user token.
const lumaId = '1587174823493243142'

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

// A selected recording can change before it actually becomes audible. Never
// attach its text, personal drafts or imported annotations to another song.
function useSharedLine(library, state, wanted) {
  const { player, key, local } = library
  const active = wanted && !local && !state.private && !!state.title &&
    state.status === 'playing' && key && key === recordingKey(player.active)
  const { doc } = useLyricDocument(library, !!active)
  const moment = useLyricMoment(doc, player, true)
  if (!active || moment.count || !moment.row) return ''
  return mediaLine(moment.row.text)
}

function useDiscord(p, settings, state, line, id, invalid) {
  const [status, setStatus] = useState('')
  const anchor = useRef(null)
  const version = useRef(0)
  const deferred = useRef()
  const detached = useRef(false)
  const publishing = useRef(null)
  useEffect(() => {
    const reset = (event) => {
      version.current++
      publishing.current = null
      anchor.current = null
      clearTimeout(deferred.current)
      if (event?.type === 'media-detach') detached.current = true
      if (!detached.current) call('presence', null).catch(() => {})
    }
    window.addEventListener('pagehide', reset)
    window.addEventListener('media-detach', reset)
    const off = window.music.events?.((event, data) => {
      if (event === 'discord-status' && publishing.current && data?.id === publishing.current) {
        setStatus(data.status === 'connected' ? 'Статус передан' :
          data.status === 'retrying' ? 'Ожидание запуска Discord' : 'Проверьте Discord и Application ID')
      }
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
    const artist = settings.discordArtist !== false
    const cover = discordCoverEnabled(settings)
    const now = performance.now()
    const reason = changed(
      anchor,
      id ? state : {},
      id ? p : {},
      [id, invalid, artist, cover, cover && state.cover, line],
      now,
    )
    if (!reason) return
    clearTimeout(deferred.current)
    const serial = ++version.current
    const active = id && state.status === 'playing' && state.title
    publishing.current = active ? id : null
    const start = Date.now() / 1000 - state.position / state.rate
    const end = (state.duration - state.position) / state.rate
    const payload = active
      ? {
          title: state.title,
          start: Math.floor(start),
          ...(line && { line }),
          ...(artist && state.artist && { artist: state.artist }),
          ...(cover && state.cover && { cover: state.cover }),
          ...(end > 0 && { end: Math.round(Date.now() / 1000 + end) }),
        }
      : null
    async function send() {
      try {
        const result = await call('presence', id, payload)
        if (serial === version.current)
          setStatus(
            invalid ? 'Проверьте Application ID' : !id ? '' : !active ? 'Ожидание музыки'
              : result === 'retrying' ? 'Ожидание запуска Discord' : 'Статус передан',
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

function useWidgets(p, state, enabled, line) {
  const [widgets, setWidgets] = useState(null)
  const latest = useRef(null)
  const anchor = useRef(null)
  const revision = useRef(0)
  const detached = useRef(false)
  const valid = enabled && !state.private && !!state.title &&
    (state.status === 'playing' || state.status === 'paused')

  function publish() {
    if (detached.current) return
    const serial = ++revision.current
    const value = latest.current
    if (!value) setWidgets(null)
    call('widgetNow', value).then((result) => {
      if (serial !== revision.current || !value) return
      const folder = result?.folder || ''
      setWidgets((prev) => prev?.folder === folder ? prev : { folder })
    }).catch(() => {
      if (serial === revision.current && value) setWidgets({ folder: '' })
    })
  }
  useEffect(() => {
    function stop(event) {
      if (event?.type === 'media-detach') detached.current = true
      revision.current++
      if (latest.current && !detached.current) call('widgetNow', null).catch(() => {})
      latest.current = null
      anchor.current = null
    }
    const off = window.music.events?.((event) => {
      if (event === 'service-ready' && latest.current) publish()
      if (event === 'request-close') {
        stop()
        detached.current = true
      }
    })
    window.addEventListener('media-detach', stop)
    window.addEventListener('pagehide', stop)
    return () => {
      off?.()
      window.removeEventListener('media-detach', stop)
      window.removeEventListener('pagehide', stop)
      stop()
    }
  }, [])
  useEffect(() => {
    if (detached.current) return
    if (!valid) {
      if (latest.current) {
        latest.current = anchor.current = null
        publish()
      }
      return
    }
    const { status, title, artist, album, position, duration, rate } = state
    latest.current = { status, title, artist, album, position, duration, rate, line }
    if (changed(anchor, state, p, [album, line], performance.now())) publish()
  })
  useEffect(() => {
    if (!valid) return
    // Keep paused widgets alive, and give readers an expiry after a crash.
    const timer = setInterval(() => { if (latest.current) publish() }, 3000)
    return () => clearInterval(timer)
  }, [valid])
  return valid ? widgets : null
}

export function useMediaLinks(p, settings, notice, lyrics) {
  const state = mediaState(p, settings)
  const enabled = settings.discord === true && !state.private
  const client = settings.clientId || lumaId
  const invalid = enabled && (typeof client !== 'string' || !/^\d{17,20}$/.test(client))
  const id = enabled && !invalid ? client : null
  const forDiscord = !!id && settings.discordLyrics === true
  const forWidgets = settings.widgetNow === true && settings.widgetLyrics === true
  const line = useSharedLine(lyrics, state, forDiscord || forWidgets || settings.smoothLyrics === true)
  const status = useDiscord(p, settings, state, forDiscord ? line : '', id, invalid)
  const widgets = useWidgets(p, state, settings.widgetNow === true, forWidgets ? line : '')
  const source = useObs(p, settings, state, notice)
  return { status, widgets, line, ...source }
}
