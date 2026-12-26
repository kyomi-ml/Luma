export function output(ctx, master) {
  let node,
    loaded,
    serial = 0
  return async (enable) => {
    const generation = ++serial
    if (node) {
      node.port.onmessage = null
      node.disconnect()
      master.disconnect(node)
      node = null
    }
    if (!enable) {
      await window.music.call('exclusive', 0)
      await ctx.setSinkId('')
      return
    }
    try {
      loaded ??= ctx.audioWorklet.addModule('/output.js')
      await loaded
      if (generation !== serial) return
      await ctx.setSinkId({ type: 'none' })
      if (generation !== serial) return
      await window.music.call('exclusive', ctx.sampleRate)
      if (generation !== serial) return
      node = new AudioWorkletNode(ctx, 'exclusive', { numberOfOutputs: 0 })
      node.port.onmessage = ({ data }) => window.music.call('pcm', data).catch(() => {})
      master.connect(node)
    } catch (e) {
      if (generation === serial) {
        await window.music.call('exclusive', 0)
        await ctx.setSinkId('')
        throw e
      }
    }
  }
}
