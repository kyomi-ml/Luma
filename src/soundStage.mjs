export const rooms = [0.65, 1.6, 2.6]

export function soundOptions(eq, complete = true) {
  const values = {}
  for (const [key, min, max, fallback] of [
    ['balance', -1, 1, 0],
    ['width', 0, 2, 1],
    ['wet', 0, 1, 0.32],
    ['lofi', 0, 1, 1],
    ['treble', 0, 12, 3],
  ]) {
    const n = eq[key]
    if (Number.isFinite(n) && n >= min && n <= max) values[key] = n
    else if (complete) values[key] = fallback
  }
  if (typeof eq.mono === 'boolean' || complete) values.mono = eq.mono === true
  if (rooms.includes(eq.room) || complete) values.room = rooms.includes(eq.room) ? eq.room : 1.6
  return values
}

// Mid/side width, then balance. For width above unity bound the worst case
// (anti-phase input) instead of asking the limiter to catch every peak.
export function stereoMatrix(eq) {
  const options = soundOptions(eq)
  const width = options.mono ? 0 : options.width
  const factor = 0.5 / Math.max(1, width)
  const l = factor * Math.min(1, 1 - options.balance)
  const r = factor * Math.min(1, 1 + options.balance)
  return [l * (1 + width), l * (1 - width), r * (1 - width), r * (1 + width)]
}

export function spatial(eq) {
  const { mono, width, balance } = soundOptions(eq)
  return mono || width !== 1 || balance !== 0
}

const impulses = new WeakMap()
function impulse(ctx, seconds) {
  // Retain one room per active context. A new duration replaces its buffer.
  const current = impulses.get(ctx)
  if (current?.seconds === seconds) return current.buffer
  const buffer = ctx.createBuffer(2, Math.floor(ctx.sampleRate * seconds), ctx.sampleRate)
  for (let i = 0; i < 2; i++) {
    const ch = buffer.getChannelData(i)
    for (let j = 0; j < ch.length; j++) ch[j] = (Math.random() * 2 - 1) * (1 - j / ch.length) ** 3
  }
  impulses.set(ctx, { seconds, buffer })
  return buffer
}

export function soundStage(ctx, input, eq) {
  let output = input
  const controls = []
  function bind(param, value) {
    const initial = value(soundOptions(eq), stereoMatrix(eq))
    param.value = initial
    controls.push({ param, value, previous: initial })
  }
  if (eq.effect === 'Высокие частоты') {
    const shelf = ctx.createBiquadFilter()
    shelf.type = 'highshelf'
    shelf.frequency.value = 6500
    bind(shelf.gain, (v) => v.treble)
    output = output.connect(shelf)
  }
  if (eq.effect === 'Реверберация' || eq.effect === 'Lo-Fi') {
    const reverb = eq.effect === 'Реверберация'
    const wet = ctx.createGain()
    const mix = ctx.createGain()
    bind(wet.gain, (v) => reverb ? v.wet : v.lofi)
    if (reverb) {
      // Preserve the original dry signal and its default 0.32 reverb send.
      const room = ctx.createConvolver()
      room.buffer = impulse(ctx, soundOptions(eq).room)
      output.connect(room).connect(wet)
      output.connect(mix)
    } else {
      const dry = ctx.createGain()
      const filter = ctx.createBiquadFilter()
      filter.type = 'lowpass'
      filter.frequency.value = 5900
      filter.Q.value = 1.1
      const shaper = ctx.createWaveShaper()
      shaper.curve = Float32Array.from(
        { length: 512 },
        (_, i) => Math.round(Math.tanh((i - 256) / 165) * 32) / 32,
      )
      bind(dry.gain, (v) => 1 - v.lofi)
      output.connect(filter).connect(shaper).connect(wet)
      output.connect(dry).connect(mix)
    }
    wet.connect(mix)
    output = mix
  }
  const enabled = spatial(eq)
  if (enabled) {
    const stereo = ctx.createGain()
    // Web Audio 'speakers' duplicates a mono source before the discrete splitter.
    stereo.channelCount = 2
    stereo.channelCountMode = 'explicit'
    const split = ctx.createChannelSplitter(2)
    const merge = ctx.createChannelMerger(2)
    output.connect(stereo).connect(split)
    for (let i = 0; i < 4; i++) {
      const gain = ctx.createGain()
      bind(gain.gain, (_, matrix) => matrix[i])
      split.connect(gain, i % 2)
      gain.connect(merge, 0, Math.floor(i / 2))
    }
    output = merge
  }
  return {
    output,
    compatible(next) {
      return enabled === spatial(next) && next.effect === eq.effect &&
        (next.effect !== 'Реверберация' || soundOptions(next).room === soundOptions(eq).room)
    },
    update(next) {
      if (!controls.length) return
      const options = soundOptions(next)
      const matrix = stereoMatrix(next)
      for (const item of controls) {
        const target = item.value(options, matrix)
        if (target === item.previous) continue
        item.param.cancelAndHoldAtTime(ctx.currentTime)
        item.param.setTargetAtTime(target, ctx.currentTime, 0.015)
        item.previous = target
      }
    },
  }
}
