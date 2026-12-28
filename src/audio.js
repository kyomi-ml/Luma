import profiles from './profiles.json'
import { output } from './output'
import { measureLevel } from './soundPlan.mjs'
import { correction, crossfade, eqPlan, loudnessCorrection } from './dsp.mjs'
import { equalizerStage } from './peq.mjs'
import { scheduleSleep } from './sleepFade.mjs'
import { soundStage } from './soundStage.mjs'
import { AlbumPcm } from './albumPcm.mjs'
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
  'Высокие частоты',
]
export { frequencies } from './equalizerGrid.mjs'
export const defaultEQ = {
  bands: 12,
  gains: presets['Ровный'],
  auto: true,
  limiter: true,
  effect: effects[0],
  preamp: 0,
}
const media = slot => slot.pcm.src ? slot.pcm : slot.audio

// Keep stable audio elements for transport events. Open the device only on demand.
export function audioEngine() {
  const tracks = Array.from({ length: 2 }, () => ({ audio: new Audio(), pcm: new AlbumPcm() }))
  let graph,
    eq = defaultEQ,
    volume = 0.7,
    normalization = 'off'
  function ready() {
    if (!graph) {
      graph = createGraph(tracks)
      graph.configure(eq)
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
    get album() {
      return graph?.current instanceof AlbumPcm
    },
    get spectrum() {
      return ready().spectrum
    },
    configure(value) {
      eq = value
      graph?.configure(value)
    },
    sleepFade(window) {
      graph?.sleepFade(window)
    },
    volume(value) {
      volume = value
      graph?.volume(value)
    },
    exclusive(value, lost, requested) {
      return ready().exclusive(value, lost, requested)
    },
    diagnostics() {
      return graph?.diagnostics() ?? null
    },
    tagLevel(audio, tags) {
      if (graph?.current === audio) graph.tagLevel(tags)
    },
    measurement(audio, info, target) {
      if (graph?.current === audio) graph.measurement(info, target)
    },
    prepare(...args) {
      graph?.prepare(...args)
    },
    cancelAlbum() {
      graph?.cancelAlbum()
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
    release() {
      graph?.release()
    },
  }
}
function createGraph(tracks) {
  const ctx = new AudioContext()
  const bus = ctx.createGain(),
    sleep = ctx.createGain(),
    master = ctx.createGain(),
    spectrum = ctx.createAnalyser()
  spectrum.fftSize = 512
  for (const slot of tracks) {
    const { audio } = slot
    audio.crossOrigin = 'anonymous'
    const fade = ctx.createGain()
    const dry = ctx.createGain()
    const level = ctx.createGain()
    ctx.createMediaElementSource(audio).connect(dry).connect(fade).connect(level).connect(bus)
    Object.assign(slot, { fade, dry, level })
  }
  let index = 0,
    stops = []
  let stage, plan, equalizer, bass, normalization = 'off'
  const exclusive = output(ctx, master)
  let route = null
  async function setExclusive(enable, lost, requested) {
    cancelAlbum()
    const request = enable ? { requested, fallback: false } : null
    route = request
    try {
      await exclusive(enable, (restored) => {
        if (route !== request) return
        route = { requested, fallback: restored, failed: !restored }
        lost?.(restored)
      })
    } catch (error) {
      if (route === request) {
        const failed = ctx.sinkId?.type === 'none'
        route = { requested, fallback: enable && !failed, failed }
      }
      throw error
    }
  }
  const configure = (eq) => {
    plan = eqPlan(eq, ctx.sampleRate)
    if (stage?.compatible(eq) && equalizer.update(eq, plan)) {
      stage.update(eq)
      if (bass) bass.gain.setTargetAtTime(plan.bass, ctx.currentTime, 0.015)
      return
    }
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
    bass = null
    if (plan.bass) {
      bass = filter('lowshelf', 105, plan.bass)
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
    equalizer = equalizerStage(ctx, tail, eq, plan)
    tail = equalizer.output
    function modulate(parameter, rate, depth) {
      const osc = ctx.createOscillator(),
        gain = ctx.createGain()
      osc.frequency.value = rate
      gain.gain.value = depth
      osc.connect(gain).connect(parameter)
      osc.start()
      stops.push(() => {
        osc.stop()
        osc.disconnect()
        gain.disconnect()
      })
    }
    if (eq.orbit) modulate(add(ctx.createStereoPanner()).pan, 0.085, 0.92)
    if (eq.effect === 'Под водой') filter('lowpass', 520)
    if (eq.effect === 'Волны') modulate(filter('lowpass', 1250).frequency, 0.27, 970)
    if (eq.effect === 'Телефон') {
      filter('highpass', 450)
      filter('lowpass', 3050)
    }
    if (['Эхо', 'Хорус'].includes(eq.effect)) {
      const wet = ctx.createGain()
      const mix = ctx.createGain()
      const delay = ctx.createDelay()
      const echo = eq.effect === 'Эхо'
      wet.gain.value = 0.32
      delay.delayTime.value = echo ? 0.32 : 0.024
      if (!echo) modulate(delay.delayTime, 0.6, 0.008)
      tail.connect(delay).connect(wet).connect(mix)
      tail.connect(mix)
      tail = mix
    }
    stage = soundStage(ctx, tail, eq)
    tail = stage.output
    if (eq.limiter) {
      const limiter = add(ctx.createDynamicsCompressor())
      limiter.threshold.value = -2
      limiter.knee.value = 1
      limiter.ratio.value = 20
      limiter.attack.value = 0.003
      limiter.release.value = 0.15
    }
    tail.connect(spectrum)
    // Disconnect both ends. A convolver or delay can otherwise keep its
    // tail audible after the user has selected a different effect.
    stops.push(() => tail.disconnect())
  }
  spectrum.connect(sleep).connect(master).connect(ctx.destination)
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
      spectrum.connect(pitchNode).connect(sleep)
    } else spectrum.connect(sleep)
  }
  // Split the stereo mix only when enabled. Opposite-phase channels must not cancel in the meter.
  function normalize(mode) {
    normalization = mode
    for (const slot of tracks) {
      const fixed = mode === 'lufs' ? loudnessCorrection(slot.info, slot.target) : correction(slot.tags, mode)
      if (mode === 'off' || fixed) {
        if (slot.splitter) {
          slot.dry.disconnect(slot.splitter)
          slot.splitter.disconnect()
          slot.splitter = slot.meters = slot.samples = null
        }
        slot.measured = null
        const source = fixed?.source ?? 'off'
        if (slot.levelSource !== source || slot.fixedGain !== fixed?.gain) {
          slot.level.gain.setTargetAtTime(fixed?.gain ?? 1, ctx.currentTime, 0.1)
          slot.levelSource = source
          slot.fixedGain = fixed?.gain
        }
        continue
      }
      if (slot.levelSource !== 'adaptive') {
        slot.levelSource = 'adaptive'
        slot.level.gain.setTargetAtTime(1, ctx.currentTime, 0.1)
      }
      const source = media(slot)
      if (slot.pcm.armed || source.paused || source.seeking || source.readyState < 3) continue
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
    slot.prepared = false
    slot.pcm.release()
    if (slot.resumeGuard) slot.audio.removeEventListener('loadedmetadata', slot.resumeGuard)
    slot.resumeGuard = null
    slot.audio.pause()
    slot.audio.removeAttribute('src')
    slot.audio.load()
    slot.fade.gain.cancelScheduledValues(ctx.currentTime)
    slot.fade.gain.value = 1
    slot.measured = null
    slot.info = slot.tags = slot.levelSource = null
    slot.fixedGain = undefined
    slot.level.gain.cancelScheduledValues(ctx.currentTime)
    slot.level.gain.value = 1
  }
  function cancelAlbum() {
    const other = tracks[1 - index]
    if (other.pcm.armed) stop(other)
  }
  function setTags(slot, tags) {
    slot.info = null
    slot.tags = tags
    const fixed = correction(tags, normalization)
    slot.levelSource = fixed?.source ?? (normalization === 'off' ? 'off' : 'adaptive')
    slot.fixedGain = fixed?.gain
    slot.level.gain.cancelScheduledValues(ctx.currentTime)
    slot.level.gain.value = fixed?.gain ?? 1
  }
  return {
    ctx,
    spectrum,
    normalize,
    sleepFade(window) {
      scheduleSleep(sleep.gain, ctx.currentTime, window)
    },
    tagLevel(tags) {
      const slot = tracks[index]
      slot.tags = tags
      slot.levelSource = null
      normalize(normalization)
    },
    measurement(info, target) {
      const slot = tracks[index]
      slot.info = info
      slot.target = target
      if (normalization === 'lufs') normalize(normalization)
    },
    diagnostics() {
      const slot = tracks[index]
      return {
        rate: ctx.sampleRate,
        state: ctx.state,
        rateFactor: media(slot).playbackRate,
        output: exclusive.status(),
        route,
        mutedSink: ctx.sinkId?.type === 'none',
        level: slot.levelSource,
        gain: slot.level.gain.value,
        preamp: plan.preamp,
        filters: plan.peq.length,
        volume: master.gain.value,
        sleep: sleep.gain.value,
        pitch: pitchNode ? semitones : 0,
      }
    },
    configure,
    pitch,
    cancelAlbum,
    prepare(url, album, tags) {
      const other = tracks[1 - index]
      cancelAlbum()
      if (!media(other).paused) return
      const boundary = tracks[index].pcm.endFrame
      if (album && boundary != null && !route && !exclusive.status()) {
        stop(other)
        setTags(other, tags)
        void other.pcm.open(ctx, other.dry, url, { startFrame: boundary })
      } else if (!other.prepared || other.audio.src !== url || other.audio.error) {
        stop(other)
        other.audio.preload = 'auto'
        other.audio.src = url
        other.prepared = true
      }
    },
    exclusive: setExclusive,
    get current() {
      return media(tracks[index])
    },
    volume(v) {
      master.gain.setTargetAtTime(v, ctx.currentTime, 0.015)
    },
    pause() {
      cancelAlbum()
      tracks.forEach((slot) => {
        slot.pcm.pause()
        slot.audio.pause()
      })
    },
    release() {
      // Profile changes may stop on a recoverable save error. Do not retain
      // an old preloaded URL, device lock or live DSP while awaiting a retry.
      clearTimeout(timer)
      tracks.forEach(stop)
      if (route || exclusive.status()) void setExclusive(false).catch(() => {})
      if (ctx.state === 'running') void ctx.suspend().catch(() => {})
    },
    async load(url, fadeSeconds, rate, slowed = false, equalPower = false, tags = null, signal, startAt = 0, options = {}) {
      await ctx.resume()
      signal?.throwIfAborted()
      clearTimeout(timer)
      const prior = tracks[index]
      index = 1 - index
      const next = tracks[index]
      const pcm = options.album && !route && !exclusive.status() && !fadeSeconds && rate === 1 && !slowed
      const margin = options.precise ? 0 : 1
      // On an automatic handover the first block is already running on the
      // same graph. Transfer the clock without re-opening or replaying it.
      if (pcm && prior.pcm.ended && !startAt && next.pcm.armed && next.pcm.src === url &&
        next.pcm.readyState === 4 && !next.pcm.paused) {
        stop(prior)
        next.pcm.activate()
        return
      }
      // The outgoing half of a paused crossfade can still point at this
      // exact URL. Only a slot explicitly prepared for playback is fresh.
      const warm = next.prepared && next.audio.src === url && next.audio.paused && !next.audio.error
      next.prepared = false
      if (!warm) stop(next)
      const duration = media(prior).paused ? 0 : fadeSeconds
      if (!duration) stop(prior)
      setTags(next, tags)
      if (pcm && !warm) {
        const opened = await next.pcm.open(ctx, next.dry, url, { at: startAt, signal, margin })
        signal?.throwIfAborted()
        if (opened == null) throw new DOMException('Aborted', 'AbortError')
        if (opened) return
      }
      if (!warm) next.audio.src = url
      // HTML media retains a pending seek before metadata is available.
      // Apply only a valid position before play to avoid a burst from 0:00.
      const length = next.audio.duration
      if (Number.isFinite(startAt) && startAt > 0 && (!Number.isFinite(length) || startAt < length - margin)) {
        if (!Number.isFinite(length)) {
          next.resumeGuard = () => {
            if (Number.isFinite(next.audio.duration) && startAt >= next.audio.duration - margin)
              next.audio.currentTime = 0
            next.resumeGuard = null
          }
          next.audio.addEventListener('loadedmetadata', next.resumeGuard, { once: true })
        }
        next.audio.currentTime = startAt
      }
      next.audio.playbackRate = rate
      next.audio.preservesPitch = !slowed
      if (duration) {
        crossfade(prior.fade.gain, next.fade.gain, ctx.currentTime, duration, equalPower)
        timer = setTimeout(() => stop(prior), duration * 1000 + 60)
      }
      await next.audio.play()
    },
  }
}
