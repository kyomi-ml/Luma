import { mediaAction, mediaLine, mediaState } from './mediaState.mjs'

const handlers = {
  play: ['play', 'canPlay'], pause: ['pause', 'canPause'],
  previoustrack: ['previous', 'canPrevious'], nexttrack: ['next', 'canNext'], seekto: ['seek', 'canSeek'],
}
export function browserControls(session, Metadata) {
  let current
  return (state, run, cover) => {
    if (!session) return
    // A user agent may already have queued an action when we detached the
    // previous handlers. Do not apply it to a new source or native session.
    current = state
    const active = state && state.status !== 'stopped'
    for (const [name, [action, permission]] of Object.entries(handlers)) {
      try {
        const handle = info => current === state && run(action, info?.seekTime)
        session.setActionHandler(name, active && state[permission] ? handle : null)
      } catch { /* Older WebViews may lack seekto. */ }
    }
    try {
      session.metadata = active ? new Metadata({
        title: state.title, artist: state.line || state.artist, album: state.album,
        artwork: !state.private && cover ? [{ src: cover }] : [],
      }) : null
    } catch {
      try { session.metadata = null } catch { /* No writable Media Session. */ }
    }
    try {
      session.playbackState = active ? (state.status === 'playing' ? 'playing' : 'paused') : 'none'
    } catch { /* Some hosts expose controls without playback state. */ }
    try {
      if (active && state.canSeek && state.duration > 0) session.setPositionState?.({
        position: state.position, duration: state.duration, playbackRate: state.rate,
      })
      else session.setPositionState?.()
    } catch { /* Playback is independent of optional browser timeline support. */ }
  }
}

function artworkUrl(state, local) {
  if (state.private || !state.title || state.status === 'stopped') return ''
  // The host never receives a URI, local file token or signed endpoint.
  return state.cover || (/^nm:\/\/app\/files\/art-[a-f0-9]{64}$/.test(local) ? local : '')
}

const fields = ['epoch', 'serial', 'en', 'status', 'canPlay', 'canPause', 'canNext', 'canPrevious', 'canSeek', 'duration', 'rate']
export function createMediaBridge({ call, browser, thumbnail, now = () => performance.now() }) {
  let player, last, lastAt, lastSeek, key, art, fallback = false, disposed = false
  let revision = 0, serial = 0, sequence = 0
  function select(action, position) {
    return !disposed && !!player && mediaAction(player, action, position)
  }
  function command(data) {
    if (!last || !data || data.epoch !== last.epoch || data.serial !== last.serial ||
        !Number.isSafeInteger(data.sequence) || data.sequence <= sequence || disposed) return false
    sequence = data.sequence
    return select(data.action, data.position)
  }
  async function sendArt(url, state, task) {
    try {
      const png = await thumbnail(url, task.signal)
      if (task.signal.aborted || !png) return
      await call('mediaArt', { epoch: state.epoch, serial: state.serial, png })
    } catch { /* A missing or unreadable cover must not interrupt playback. */ }
  }
  async function publish(state, cover) {
    let result
    try { result = await call('mediaSync', state) } catch { /* Browser fallback below. */ }
    if (disposed || last !== state) return
    if (result?.smtc !== true) {
      art?.abort()
      art = undefined
      fallback = true
      browser(state, select, cover.startsWith('https://') ? cover : '')
      return
    }
    if (fallback) browser(null)
    fallback = false
    if (result.active !== false && cover && !art) {
      art = new AbortController()
      void sendArt(cover, state, art)
    }
  }
  function sync(p, settings, epoch, line) {
    if (disposed) return
    player = p
    const view = mediaState(p, settings)
    const cover = artworkUrl(view, p.active?.cover)
    const identity = JSON.stringify([epoch, view.mediaKey, p.playId, p.index, view.private, view.title,
      view.artist, view.album, cover])
    if (identity !== key) {
      art?.abort()
      art = undefined
      key = identity
      serial++
      if (last?.epoch !== epoch) sequence = 0
      // Clear any potentially identifying browser data before the next IPC.
      if (fallback) browser(null)
    }
    // Smooth 0.6 reads Title and Artist from the current Windows session.
    // A changed line is metadata on the same recording, never a new serial.
    const caption = settings.smoothLyrics === true && !view.private && view.title && view.status === 'playing'
      ? mediaLine(line) : ''
    const state = {
      epoch, serial, en: settings.language === 'en', private: view.private, status: view.status,
      title: view.title || 'Luma', artist: view.artist, album: view.album,
      ...(caption && { line: caption }),
      position: view.position, duration: view.duration, rate: view.rate,
      canPlay: view.canPlay, canPause: view.canPause, canPrevious: view.canPrevious,
      canNext: view.canNext, canSeek: view.canSeek,
    }
    const time = now()
    // SMTC interpolates position. Publish an immediate correction after a
    // seek, tempo or state change, plus a periodic anchor while playing.
    if (last && last.line === state.line && lastSeek === p.seekId && fields.every(field => last[field] === state[field])) {
      const playing = state.status === 'playing'
      const expected = last.position + (playing ? (time - lastAt) * state.rate / 1000 : 0)
      if (Math.abs(state.position - expected) < (playing ? 0.8 : 0.01) && (!playing || time - lastAt < 5000)) return
    }
    lastSeek = p.seekId
    lastAt = time
    last = { ...state, revision: ++revision }
    void publish(last, cover)
  }
  function dispose() {
    disposed = true
    player = undefined
    art?.abort()
    if (fallback) browser(null)
    if (last) void call('mediaSync', {
      epoch: last.epoch, serial: ++serial, revision: ++revision, private: true, status: 'stopped',
    }).catch(() => {})
  }
  return { sync, dispose, command }
}
