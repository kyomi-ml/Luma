import profiles from './profiles.json'
import { output } from './output'
import { measureLevel } from './soundPlan.mjs'
import { correction, eqPlan } from './dsp.mjs'
import { stereoStage } from './stereo.mjs'
export const presets = {
  Ровный: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
  Бас: [6, 5, 4, 3, 1, 0, -1, -1, 0, 1, 1, 0],
  Рок: [4, 3, 2, 0, -2, -1, 1, 3, 4, 4, 3, 2],
  Вокал: [-4, -3, -1, 0, 1, 3, 4, 4, 3, 1, 0, -1],
  Электроника: [5, 4, 3, 1, 0, -2, -1, 2, 2, 4, 4, 3],
}
export const effects = [
  'Без эффекта',
  'Под водой',
  'Волны',
  'Lo-Fi',
  'Телефон',
  'Эхо',
  'Хорус',
  'Реверберация',
]
export const frequencies = [32, 56, 100, 180, 320, 560, 1000, 1800, 3200, 5600, 10000, 16000]
export const defaultEQ = {
  bands: 12,
  gains: presets['Ровный'],
  auto: true,
  limiter: true,
  effect: effects[0],
  preamp: 0,
}
// Keep stable audio elements for transport events. Open the device only on demand.
export function audioEngine() {
  const tracks = [{ audio: new Audio() }, { audio: new Audio() }]
  let graph,
    eq = defaultEQ,
    center = 0,
    volume = 0.7,
    normalization = 'off'
  function ready() {
    if (!graph) {
      graph = createGraph(tracks)
      graph.configure(eq)
      graph.adjustCenter(center)
      graph.volume(volume)
      graph.normalize(normalization)
    }
    return graph
  }
  return {
    tracks,
    get ctx() {
      return ready().ctx
    },
    get current() {
      return graph?.current ?? tracks[0].audio
    },
    get spectrum() {
      return ready().spectrum
    },
    configure(value) {
      eq = value
      graph?.configure(value)
    },
    adjustCenter(value) {
      center = value
      graph?.adjustCenter(value)
    },
    volume(value) {
      volume = value
      graph?.volume(value)
    },
    exclusive(value, lost) {
      return ready().exclusive(value, lost)
    },
    diagnostics() {
      return graph?.diagnostics() ?? null
    },
    tagLevel(audio, tags) {
      if (graph?.current === audio) graph.tagLevel(tags)
    },
    prepare(url) {
      graph?.prepare(url)
    },
    normalize(mode) {
      normalization = mode === true ? 'adaptive' : mode || 'off'
      graph?.normalize(normalization)
    },
    pitch(value) {
      if (value || graph) return ready().pitch(value)
    },
    load(...args) {
      return ready().load(...args)
    },
    pause() {
      graph?.pause()
    },
  }
}
function createGraph(tracks) {
  const ctx = new AudioContext()
  const bus = ctx.createGain(),
    master = ctx.createGain(),
    spectrum = ctx.createAnalyser()
  spectrum.fftSize = 512
  const stereo = stereoStage(ctx, bus)
  for (const slot of tracks) {
    const { audio } = slot
    audio.crossOrigin = 'anonymous'
    const fade = ctx.createGain()
    const dry = ctx.createGain()
    const level = ctx.createGain()
    ctx.createMediaElementSource(audio).connect(dry).connect(fade).connect(level).connect(stereo.input)
    Object.assign(slot, { fade, dry, level })
  }
  let index = 0,
    stops = []
  let room, plan, normalization = 'off'
  const exclusive = output(ctx, master)
  const configure = (eq) => {
    bus.disconnect()
    stops.forEach((stop) => stop())
    stops = []
    let tail = bus
    function add(node) {
      tail.connect(node)
      tail = node
      return node
    }
    function filter(type, freq, gain = 0) {
      const f = add(ctx.createBiquadFilter())
      f.type = type
      f.frequency.value = freq
      f.Q.value = 1.1
      f.gain.value = gain
      return f
    }
    const profile = profiles[eq.profile]
    if (profile?.filters) {
      add(ctx.createGain()).gain.value = 10 ** (profile.preamp / 20)
      for (const [type, hz, db, q] of profile.filters)
        filter(type === 'PK' ? 'peaking' : type === 'LSC' ? 'lowshelf' : 'highshelf', hz, db).Q.value = q
    }
    if (eq.bass) {
      filter('lowshelf', 105, eq.bass)
      const comp = add(ctx.createDynamicsCompressor())
      comp.threshold.value = -14
      comp.knee.value = 9
      comp.ratio.value = 3
      comp.attack.value = 0.012
      comp.release.value = 0.16
    }
    if (eq.level) {
      const comp = add(ctx.createDynamicsCompressor())
      comp.threshold.value = -24
      comp.knee.value = 16
      comp.ratio.value = 4
      comp.attack.value = 0.03
      comp.release.value = 0.5
      add(ctx.createGain()).gain.value = 1.8
    }
    plan = eqPlan(eq, ctx.sampleRate)
    const { gains, peq, preamp } = plan
    add(ctx.createGain()).gain.value = 10 ** (preamp / 20)
    gains.forEach((g, i) => filter('peaking', frequencies[i * (12 / eq.bands)], g))
    for (const { hz, db, q } of peq) filter('peaking', hz, db).Q.value = q
    function modulate(parameter, rate, depth) {
      const osc = ctx.createOscillator(),
        gain = ctx.createGain()
      osc.frequency.value = rate
      gain.gain.value = depth
      osc.connect(gain).connect(parameter)
      osc.start()
      stops.push(() => osc.stop())
    }
    if (eq.orbit) modulate(add(ctx.createStereoPanner()).pan, 0.085, 0.92)
    if (eq.effect === 'Под водой') filter('lowpass', 520)
    if (eq.effect === 'Волны') modulate(filter('lowpass', 1250).frequency, 0.27, 970)
    if (eq.effect === 'Телефон') {
      filter('highpass', 450)
      filter('lowpass', 3050)
    }
    if (eq.effect === 'Lo-Fi') {
      filter('lowpass', 5900)
      const shaper = add(ctx.createWaveShaper())
      shaper.curve = Float32Array.from(
        { length: 512 },
        (_, i) => Math.round(Math.tanh((i - 256) / 165) * 32) / 32,
      )
    }
    if (['Эхо', 'Хорус', 'Реверберация'].includes(eq.effect)) {
      const wet = ctx.createGain(),
        mix = ctx.createGain()
      wet.gain.value = 0.32
      tail.connect(mix)
      if (eq.effect === 'Реверберация') {
        const reverb = ctx.createConvolver()
        if (!room) {
          const buffer = ctx.createBuffer(2, ctx.sampleRate * 1.6, ctx.sampleRate)
          for (let i = 0; i < 2; i++) {
            const ch = buffer.getChannelData(i)
            for (let j = 0; j < ch.length; j++) ch[j] = (Math.random() * 2 - 1) * (1 - j / ch.length) ** 3
          }
          room = buffer
        }
        reverb.buffer = room
        tail.connect(reverb).connect(wet)
      } else {
        const delay = ctx.createDelay()
        const echo = eq.effect === 'Эхо'
        delay.delayTime.value = echo ? 0.32 : 0.024
        if (!echo) modulate(delay.delayTime, 0.6, 0.008)
        tail.connect(delay).connect(wet)
      }
      wet.connect(mix)
      tail = mix
    }
    if (eq.limiter) {
      const limiter = add(ctx.createDynamicsCompressor())
      limiter.threshold.value = -2
      limiter.knee.value = 1
      limiter.ratio.value = 20
      limiter.attack.value = 0.003
      limiter.release.value = 0.15
    }
    tail.connect(spectrum)
  }
  spectrum.connect(master).connect(ctx.destination)
  let pitchNode,
    pitchModule,
    semitones = 0
  async function pitch(value) {
    semitones = value
    if (value && !pitchNode) {
      pitchModule ??= ctx.audioWorklet.addModule('/pitch.js')
      await pitchModule
      pitchNode ??= new AudioWorkletNode(ctx, 'shift', { outputChannelCount: [2] })
    }
    if (!pitchNode) return
    spectrum.disconnect()
    pitchNode.disconnect()
    if (semitones) {
      pitchNode.port.postMessage(semitones)
      spectrum.connect(pitchNode).connect(master)
    } else spectrum.connect(master)
  }
  // Split the stereo mix only when enabled. Opposite-phase channels must not cancel in the meter.
  function normalize(mode) {
    normalization = mode
    for (const slot of tracks) {
      const fixed = correction(slot.tags, mode)
      if (mode === 'off' || fixed) {
        if (slot.splitter) {
          slot.dry.disconnect(slot.splitter)
          slot.splitter.disconnect()
          slot.splitter = slot.meters = slot.samples = null
        }
        slot.measured = null
        const source = fixed?.source ?? 'off'
        if (slot.levelSource !== source) {
          slot.level.gain.setTargetAtTime(fixed?.gain ?? 1, ctx.currentTime, 0.1)
          slot.levelSource = source
        }
        continue
      }
      if (slot.levelSource !== 'adaptive') {
        slot.levelSource = 'adaptive'
        slot.level.gain.setTargetAtTime(1, ctx.currentTime, 0.1)
      }
      if (slot.audio.paused || slot.audio.seeking || slot.audio.readyState < 3) continue
      if (!slot.splitter) {
        slot.splitter = ctx.createChannelSplitter(2)
        slot.dry.connect(slot.splitter)
        slot.meters = [0, 1].map((channel) => {
          const meter = ctx.createAnalyser()
          meter.fftSize = 4096
          slot.splitter.connect(meter, channel)
          return meter
        })
        slot.samples = slot.meters.map((meter) => new Float32Array(meter.fftSize))
      }
      slot.meters.forEach((meter, i) => meter.getFloatTimeDomainData(slot.samples[i]))
      const measured = measureLevel(slot.samples, slot.measured)
      if (!measured || measured === slot.measured) continue
      const gain = slot.level.gain
      gain.setTargetAtTime(measured.gain, ctx.currentTime, measured.gain < gain.value ? 0.09 : 0.65)
      slot.measured = measured
    }
  }
  let timer
  function stop(slot) {
    slot.audio.pause()
    slot.audio.removeAttribute('src')
    slot.audio.load()
    slot.fade.gain.cancelScheduledValues(ctx.currentTime)
    slot.fade.gain.value = 1
    slot.measured = null
    slot.tags = slot.levelSource = null
    slot.level.gain.cancelScheduledValues(ctx.currentTime)
    slot.level.gain.value = 1
  }
  return {
    ctx,
    spectrum,
    normalize,
    tagLevel(tags) {
      const slot = tracks[index]
      slot.tags = tags
      slot.levelSource = null
      normalize(normalization)
    },
    diagnostics() {
      const slot = tracks[index]
      return {
        rate: ctx.sampleRate,
        state: ctx.state,
        rateFactor: slot.audio.playbackRate,
        output: exclusive.status(),
        mutedSink: ctx.sinkId?.type === 'none',
        level: slot.levelSource,
        gain: slot.level.gain.value,
        preamp: plan.preamp,
        filters: plan.peq.length,
        volume: master.gain.value,
        pitch: pitchNode ? semitones : 0,
      }
    },
    configure,
    pitch,
    prepare(url) {
      const other = tracks[1 - index]
      if (other.audio.paused && other.audio.src !== url) {
        stop(other)
        other.audio.preload = 'auto'
        other.audio.src = url
      }
    },
    exclusive,
    adjustCenter: stereo.adjust,
    get current() {
      return tracks[index].audio
    },
    volume(v) {
      master.gain.setTargetAtTime(v, ctx.currentTime, 0.015)
    },
    pause() {
      tracks.forEach((slot) => slot.audio.pause())
    },
    async load(url, fadeSeconds, rate, slowed = false, dj = false, tags = null) {
      await ctx.resume()
      clearTimeout(timer)
      const prior = tracks[index]
      index = 1 - index
      const next = tracks[index]
      const warm = next.audio.src === url && next.audio.paused && !next.audio.error
      if (!warm) stop(next)
      const duration = prior.audio.paused ? 0 : fadeSeconds
      if (!duration) stop(prior)
      if (!warm) next.audio.src = url
      // Apply tags before playback. The other crossfade slot keeps its own gain.
      next.tags = tags
      const fixed = correction(tags, normalization)
      next.levelSource = fixed?.source ?? (normalization === 'off' ? 'off' : 'adaptive')
      next.level.gain.cancelScheduledValues(ctx.currentTime)
      next.level.gain.value = fixed?.gain ?? 1
      next.audio.playbackRate = rate
      next.audio.preservesPitch = !slowed
      if (duration) {
        const t = ctx.currentTime
        prior.fade.gain.cancelScheduledValues(t)
        prior.fade.gain.setValueAtTime(prior.fade.gain.value, t)
        if (dj)
          prior.fade.gain.setValueCurveAtTime(
            Float32Array.from({ length: 64 }, (_, i) => Math.cos((i * Math.PI) / 126)),
            t + 0.001,
            duration,
          )
        else prior.fade.gain.linearRampToValueAtTime(0, t + duration)
        next.fade.gain.setValueAtTime(0, t)
        if (dj)
          next.fade.gain.setValueCurveAtTime(
            Float32Array.from({ length: 64 }, (_, i) => Math.sin((i * Math.PI) / 126)),
            t + 0.001,
            duration,
          )
        else next.fade.gain.linearRampToValueAtTime(1, t + duration)
        timer = setTimeout(() => stop(prior), duration * 1000 + 60)
      }
      await next.audio.play()
    },
  }
}
