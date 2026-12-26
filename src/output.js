export function output(ctx, master) {
  let loaded, current
  let serial = 0

  function detach() {
    if (!current) return
    const { node, off } = current
    current = null
    off()
    node.port.onmessage = node.onprocessorerror = null
    node.port.close()
    master.disconnect(node)
    node.disconnect()
  }
  async function restore() {
    // A crashed service cannot answer the stop command. Restore the browser sink even in that case.
    try {
      await window.music.call('exclusive', 0)
    } catch {}
    await ctx.setSinkId('')
  }
  async function route(enable, lost) {
    const generation = ++serial
    detach()
    if (!enable) return restore()
    if (!ctx.setSinkId || !ctx.audioWorklet) throw Error('Монопольный вывод недоступен в этом WebView2.')
    try {
      loaded ??= ctx.audioWorklet.addModule('/output.js').catch((error) => {
        loaded = null
        throw error
      })
      await loaded
      if (generation !== serial) return
      await ctx.setSinkId({ type: 'none' })
      if (generation !== serial) return
      const { session, ...format } = await window.music.call('exclusive', ctx.sampleRate)
      if (generation !== serial) return
      if (!session) throw Error('Нет подтверждения от WASAPI.')
      const node = new AudioWorkletNode(ctx, 'exclusive', { numberOfOutputs: 0 })
      const state = { format, running: false, accepted: 0, dropped: 0 }
      const queue = []
      const fail = async () => {
        if (generation !== serial) return
        const recovery = ++serial
        detach()
        let restored = false
        try {
          await restore()
          restored = true
        } catch {}
        if (recovery === serial) lost?.(restored)
      }
      const off = window.music.events((name, id) => {
        if (name === 'outputStarted' && id === session) state.running = true
        if (name === 'service-down' || (name === 'outputLost' && id === session)) fail()
      })
      current = { node, off, state }
      let sending = false,
        failures = 0
      // Only one HTTP request in flight. Drop stale PCM on a stall instead of growing latency without bound.
      async function drain() {
        sending = true
        while (generation === serial && queue.length) {
          const ok = await window.music.call('pcm', session, queue.shift()).catch(() => false)
          if (ok) {
            state.accepted++
            failures = 0
          } else {
            state.dropped++
            if (++failures >= 4) return fail()
          }
        }
        sending = false
      }
      node.port.onmessage = ({ data }) => {
        if (generation !== serial) return
        if (queue.length >= 6) {
          state.dropped++
          queue.shift()
        }
        queue.push(data)
        if (!sending) drain()
      }
      node.onprocessorerror = fail
      master.connect(node)
    } catch (error) {
      if (generation === serial) {
        detach()
        await restore()
        throw error
      }
    }
  }
  route.status = () => current?.state ?? null
  return route
}
