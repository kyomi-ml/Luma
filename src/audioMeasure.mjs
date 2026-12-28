import { analyse } from './analysis.mjs'

const hours = 24
const edgeFrames = 18000
const blockSize = 4096
const powerToLufs = (power) => -0.691 + 10 * Math.log10(power)
const absoluteGate = 10 ** ((-70 + 0.691) / 10)

// K-weighting for mono and stereo. Recompute the shelving and high-pass
// coefficients at the actual sample rate instead of assuming 48 kHz.
function channelMeter(rate) {
  const k = Math.tan(Math.PI * 1681.9744509555 / rate)
  const q = 0.70717523695542
  const high = 10 ** (3.99984385397 / 20)
  const middle = high ** 0.499666774155
  const scale = 1 + k / q + k * k
  const b0 = (high + middle * k / q + k * k) / scale
  const b1 = 2 * (k * k - high) / scale
  const b2 = (high - middle * k / q + k * k) / scale
  const a1 = 2 * (k * k - 1) / scale
  const a2 = (1 - k / q + k * k) / scale
  const bass = Math.tan(Math.PI * 38.135470876 / rate)
  const damping = bass / 0.500327037324
  const divisor = 1 + damping + bass * bass
  const c1 = 2 * (bass * bass - 1) / divisor
  const c2 = (1 - damping + bass * bass) / divisor
  let z1 = 0, z2 = 0, z3 = 0, z4 = 0
  let a = 0, b = 0, c = 0, sample = 0, inter = 0
  return {
    power: 0,
    weighted: 0,
    run(data, from, to) {
      let sum = 0, weighted = 0
      for (let i = from; i < to; i++) {
        const d = data[i]
        const shelf = b0 * d + z1
        z1 = b1 * d + z2 - a1 * shelf
        z2 = b2 * d - a2 * shelf
        const filtered = shelf + z3
        z3 = -2 * shelf + z4 - c1 * filtered
        z4 = shelf - c2 * filtered
        weighted += filtered * filtered
        sum += d * d
        sample = Math.max(sample, Math.abs(d))
        // Inter-sample estimate, not a certified true-peak measurement.
        // Evaluate a cubic at 1/4, 1/2, 3/4 across adjacent sample pairs.
        // The largest absolute coefficient sum is 1.25, so quieter
        // intervals cannot improve a peak already found.
        if (Math.max(Math.abs(a), Math.abs(b), Math.abs(c), Math.abs(d)) > inter * 0.8) {
          inter = Math.max(inter, sample,
            Math.abs(-9 * a + 111 * b + 29 * c - 3 * d) / 128,
            Math.abs(-a + 9 * b + 9 * c - d) / 16,
            Math.abs(-3 * a + 29 * b + 111 * c - 9 * d) / 128)
        }
        a = b
        b = c
        c = d
      }
      this.power = sum
      this.weighted = weighted
      if (!Number.isFinite(weighted + sum)) throw Error('samples')
      if (sum === 0 && Math.max(Math.abs(z1), Math.abs(z2), Math.abs(z3), Math.abs(z4)) < 1e-25)
        z1 = z2 = z3 = z4 = 0
    },
    peaks() {
      return { sample, inter: Math.max(sample, inter) }
    },
  }
}

// Keep one scalar per audible 400 ms window (10/s), never the source PCM.
function integrated() {
  const pages = []
  let count = 0, sum = 0
  return {
    add(value) {
      if (!(value > absoluteGate)) return
      const position = count % blockSize
      if (!position) pages.push(new Float32Array(blockSize))
      pages.at(-1)[position] = value
      count++
      sum += value
    },
    finish() {
      if (!count) return null
      const gate = Math.max(absoluteGate, sum / count / 10)
      let total = 0, included = 0
      for (const page of pages) {
        for (const value of page) {
          if (value <= gate) continue
          total += value
          included++
        }
      }
      return included ? powerToLufs(total / included) : null
    },
  }
}

export function audioMeter(rate, channels) {
  if (!Number.isInteger(rate) || rate < 8000 || rate > 192000 || ![1, 2].includes(channels))
    throw Error('format')
  const meters = Array.from({ length: channels }, () => channelMeter(rate))
  const loudness = integrated()
  const front = new Float32Array(edgeFrames)
  const back = new Float32Array(edgeFrames)
  const energy = new Float64Array(40)
  // Tonality and tempo use a bounded, decimated excerpt. Every sample
  // still participates in integrated level, peaks and edge detection.
  const stride = Math.max(1, Math.round(rate / 11025))
  const capacity = Math.ceil(90 * rate / stride)
  const excerpt = Array.from({ length: channels }, () => new Float32Array(capacity))
  const energyByChannel = new Float64Array(channels)
  let captured = 0, decimation = 0, left = 0, right = 0
  let frame = 0, samples = 0, frameStart = 0, next = Math.round(rate * 0.01)
  let segment = 0, sum = 0, window = 0, rmsTotal = 0
  let first = -1, last = -1, closed = false
  function finalizeFrame(full) {
    const length = samples - frameStart
    const rms = Math.sqrt(segment / length / channels)
    rmsTotal += rms
    if (frame < edgeFrames) front[frame] = rms
    back[frame % edgeFrames] = rms
    if (rms > 0.003) {
      if (first < 0) first = frame
      last = frame
    }
    const index = frame % 40
    window -= energy[index]
    energy[index] = sum
    window += sum
    frame++
    if (full && frame >= 40 && frame % 10 === 0)
      loudness.add(window / (samples - Math.round((frame - 40) * rate / 100)))
    frameStart = samples
    next = Math.round((frame + 1) * rate / 100)
    segment = sum = 0
  }
  return {
    push(input) {
      const n = input[0]?.length
      if (closed || input.length !== channels || !n || input.some((values) => values.length !== n) ||
          samples + n > rate * 3600 * hours) throw Error('length')
      for (let i = 0; i < n;) {
        const end = Math.min(n, i + next - samples)
        for (let ch = 0; ch < channels; ch++) {
          const meter = meters[ch]
          meter.run(input[ch], i, end)
          segment += meter.power
          sum += meter.weighted
        }
        if (captured < capacity && (first >= 0 || segment > 0)) {
          for (let p = i; p < end && captured < capacity; p++) {
            left += input[0][p]
            if (channels === 2) right += input[1][p]
            if (++decimation === stride) {
              excerpt[0][captured] = left / stride
              energyByChannel[0] += left ** 2
              if (channels === 2) {
                excerpt[1][captured] = right / stride
                energyByChannel[1] += right ** 2
              }
              captured++
              left = right = decimation = 0
            }
          }
        }
        samples += end - i
        i = end
        if (samples === next) finalizeFrame(true)
      }
    },
    finish() {
      if (closed || !samples) throw Error('length')
      closed = true
      if (samples > frameStart) finalizeFrame(false)
      const duration = samples / rate
      const start = first < 0 ? 0 : Math.max(0, first / 100 - 0.1)
      const end = last < 0 ? duration : Math.min(duration, (last + 1) / 100 + 0.12)
      const threshold = Math.max(0.012, rmsTotal / frame * 0.58)
      const head = front.findIndex((v) => v > threshold) / 100
      let tail = end
      for (let i = frame - 1; i >= Math.max(0, frame - edgeFrames); i--) {
        if (back[i % edgeFrames] > threshold) {
          tail = (i + 1) / 100
          break
        }
      }
      const peaks = meters.map((meter) => meter.peaks())
      // Pick one whole channel to avoid both anti-phase cancellation and
      // introducing discontinuities by switching sides at block boundaries.
      const channel = energyByChannel[1] > energyByChannel[0] ? 1 : 0
      const excerptInfo = captured ? analyse(excerpt[channel].subarray(0, captured), rate / stride) : null
      return {
        duration,
        first: start,
        last: end,
        intro: head - start > 6 && head < duration * 0.32 ? head : start,
        outro: end - tail > 6 && tail > duration * 0.68 ? tail : end,
        bpm: excerptInfo?.bpm ?? 0,
        key: excerptInfo?.key ?? null,
        lufs: loudness.finish(),
        samplePeak: Math.max(...peaks.map((v) => v.sample)),
        interPeak: Math.max(...peaks.map((v) => v.inter)),
        rate,
      }
    },
  }
}
