// Magnitude of cascaded Web Audio peaking filters in dB. The preview does
// not create an audio context or ask Windows to open a playback device.
export function responseAt(bands, rate, hz) {
  const w = (2 * Math.PI * hz) / rate
  const sin = Math.sin(w)
  const cos = Math.cos(w)
  let db = 0
  for (const band of bands) {
    const center = (2 * Math.PI * band.hz) / rate
    const a = 10 ** (band.db / 40)
    const b = (sin * Math.sin(center)) / (2 * band.q)
    const d = (cos - Math.cos(center)) ** 2
    db += 10 * Math.log10((d + (b * a) ** 2) / (d + (b / a) ** 2))
  }
  return db
}

// The plot shows the cascade. Subtract the other filters so the handle
// follows the pointer even if two neighbouring bells overlap.
export function dragPoint(x, y, bound, rate, others) {
  const limit = Math.min(20000, rate / 2)
  const u = Math.min(1, Math.max(0, x))
  const hz = Math.min(Math.ceil(rate / 2) - 1, Math.round(20 * (limit / 20) ** u))
  const db = (1 - 2 * y) * bound - responseAt(others, rate, hz)
  return { hz, db: Math.min(12, Math.max(-12, Math.round(10 * db) / 10)) }
}

// Keep the surrounding compressor, delay and playback stream intact during
// PEQ edits. Rebuild only if the graph shape or a different effect changed.
export function equalizerStage(ctx, input, eq, plan) {
  const preamp = ctx.createGain()
  preamp.gain.value = 10 ** (plan.preamp / 20)
  let output = input.connect(preamp)
  const gain = (row, value) => (row.enabled === false || value.peqBypass === true ? 0 : row.db)
  function bell(hz, db, q) {
    const node = ctx.createBiquadFilter()
    node.type = 'peaking'
    node.frequency.value = hz
    node.gain.value = db
    node.Q.value = q
    output = output.connect(node)
    return node
  }
  const graphic = plan.gains.map((db, i) => bell(plan.hz[i], db, plan.q))
  const nodes = plan.bands.map((row) => bell(row.hz, gain(row, eq), row.q))
  const staticKeys = ['profile', 'level', 'orbit', 'effect', 'limiter']
  function adjust(param, value, tau = 0.008) {
    const now = ctx.currentTime
    param.cancelAndHoldAtTime(now)
    param.setTargetAtTime(value, now, tau)
  }
  return {
    output,
    update(next, target) {
      if (target.bands.length !== nodes.length || target.hz.length !== graphic.length ||
        target.q !== plan.q || target.hz.some((f, i) => f !== plan.hz[i]) ||
        !!target.bass !== !!plan.bass || staticKeys.some((key) => next[key] !== eq[key]))
        return false
      // Lower the preamp promptly for a boost and ease back after cutting a band.
      if (plan.preamp !== target.preamp)
        adjust(preamp.gain, 10 ** (target.preamp / 20), target.preamp < plan.preamp ? 0.001 : 0.025)
      graphic.forEach((node, i) => {
        if (target.gains[i] !== plan.gains[i]) adjust(node.gain, target.gains[i])
      })
      nodes.forEach((node, i) => {
        const from = plan.bands[i]
        const to = target.bands[i]
        if (from.hz !== to.hz) adjust(node.frequency, to.hz)
        if (from.q !== to.q) adjust(node.Q, to.q)
        if (gain(from, eq) !== gain(to, next)) adjust(node.gain, gain(to, next))
      })
      plan = target
      eq = next
      return true
    },
  }
}
