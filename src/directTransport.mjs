// A Direct session owns just one selected recording. Never carry it over to a different source.
export function directTransport(api, update, finish) {
  let state = null
  let timer
  let factor = 1
  function stop(reason = 'stopped', error) {
    if (!state) return
    const old = state
    state = null
    clearTimeout(timer)
    api.call('directStop', old.session).catch(() => {})
    finish(old, reason, error)
  }
  function patch(changes) {
    state = { ...state, ...changes }
    update(state)
  }
  function transientGain(next) {
    if (!state?.wave || !Number.isFinite(next) || factor === next) return
    factor = Math.min(1, Math.max(0, next))
    command('gain', state.volume, true)
  }
  function command(action, value, transient = false) {
    if (!state?.wave) return
    const { session } = state
    if (action === 'gain') {
      if (!Number.isFinite(value)) return
      value = Math.max(0, Math.min(1, value))
      if (!transient)
        patch({ volume: value, levelEdited: true, beforeMute: value || state.volume || state.beforeMute })
      value *= factor
    } else if (action === 'seek') {
      if (!Number.isFinite(value)) return
      value = Math.max(0, Math.min(state.duration, value))
      patch({ elapsed: value })
    }
    api
      .call('directControl', session, action, value)
      .catch(() => false)
      .then((ok) => {
        if (!ok && state?.session === session) stop('lost')
      })
  }
  async function start(track, device, elapsed, current) {
    if (state || !track?.file || !device) return
    factor = 1
    const session = crypto.randomUUID()
    const volume = Number.isFinite(current) ? Math.min(0.25, Math.max(0, current)) : 0
    patch({
      session,
      track,
      device,
      elapsed,
      volume,
      beforeMute: volume || 0.1,
      playing: false,
      loading: true,
    })
    timer = setTimeout(() => stop('lost'), 10000)
    try {
      const info = await api.call('directStart', session, track.file, device, elapsed, volume)
      if (state?.session !== session) {
        api.call('directStop', session).catch(() => {})
        return
      }
      if (info?.session !== session || !info.wave?.rate || !info.format) return stop('lost')
      patch({
        wave: info.wave,
        format: info.format,
        duration: info.wave.frames / info.wave.rate,
        elapsed: info.wave.frame / info.wave.rate,
      })
      command('play')
    } catch (error) {
      if (state?.session === session) stop('failed', error)
    }
  }
  function event(name, data) {
    if (!state) return
    if (name === 'service-down') return stop('lost')
    if (name !== 'directState' || data?.session !== state.session) return
    if (data.reason) return stop(data.reason)
    if (!state.wave) return
    clearTimeout(timer)
    patch({ elapsed: data.frame / state.wave.rate, playing: data.playing, gain: data.gain, loading: false })
  }
  return { start, stop, event, command, transientGain, current: () => state }
}
