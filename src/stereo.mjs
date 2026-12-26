// M = (L+R)/2. Subtract M from stereo for the sides, then mix back a filtered M.
// A high shelf leaves low bass in place when reducing the centre.
export function stereoStage(ctx, output) {
  const input = ctx.createGain(),
    mid = ctx.createGain(),
    negative = ctx.createGain()
  mid.channelCountMode = 'explicit'
  mid.channelCount = 1
  negative.gain.value = -1
  const sides = ctx.createGain(),
    shelf = ctx.createBiquadFilter()
  shelf.type = 'highshelf'
  shelf.frequency.value = 155
  input.connect(mid).connect(negative).connect(sides)
  input.connect(sides).connect(output)
  mid.connect(shelf).connect(output)
  return {
    input,
    adjust(value = 0) {
      const n = Math.max(-100, Math.min(100, value)) / 100
      shelf.gain.setTargetAtTime(30 * Math.min(n, 0), ctx.currentTime, 0.018)
      sides.gain.setTargetAtTime(1 - Math.max(n, 0), ctx.currentTime, 0.018)
    },
  }
}
