import { useEffect, useRef, useState } from 'react'
import { storedValue, writer } from './storage.mjs'
import { profileLimit, profileTitle, savedProfiles, soundSnapshot, soundText as say } from './soundProfiles.mjs'
import { directSleepGain, sleepWindow } from './sleepFade.mjs'
import { keepsAlbumEdges, playRate } from './soundPlan.mjs'

function useSleep({ sleep, settings, playing, loading, direct, elapsed, duration,
  active, playId, engine, native, analysis, loop, rate: requestedRate }) {
  const plan = useRef(null)
  const directPlan = useRef(null)
  const multiplier = useRef(1)
  useEffect(() => () => {
    if (plan.current) engine.sleepFade(null)
    if (multiplier.current !== 1) native.transientGain(1)
    plan.current = null
    directPlan.current = null
    multiplier.current = 1
  }, [engine, native])
  const fade = settings.sleepFade ?? 5
  const session = direct?.session
  const running = direct ? direct.playing && !direct.loading : playing && !loading
  const track = sleep === 'track' && running
  const position = track ? direct?.elapsed ?? elapsed : 0
  const length = track ? direct?.duration ?? duration : 0
  const rate = direct ? 1 : requestedRate ?? playRate(settings)
  const info = !direct && track && !keepsAlbumEdges(active, settings) ? analysis?.current : null
  const trim = settings.trimLong ? info?.outro : settings.skipSilence ? info?.last : null
  const end = trim > 0 && trim < length && length > 8 ? trim : length
  const remaining = track && end && (direct || !loop?.b) ? Math.max(0, end - position) / rate : null
  useEffect(() => {
    const now = Date.now()
    const deadline = remaining != null ? now + remaining * 1000 : sleep
    const timing = running && sleepWindow(deadline, now, fade)
    if (!session) {
      directPlan.current = null
      multiplier.current = 1
      if (!timing && !plan.current) return
      // Re-arm only on a seek, resume, playback rate or timer change. Ordinary
      // position notifications must not keep restarting the automation curve.
      if (timing && plan.current?.playId === playId && plan.current.fade === fade &&
        Math.abs(plan.current.deadline - deadline) < 280) return
      engine.sleepFade(timing || null)
      plan.current = timing ? { deadline, playId, fade } : null
      return
    }
    if (plan.current) {
      engine.sleepFade(null)
      plan.current = null
    }
    if (directPlan.current && directPlan.current.session !== session) multiplier.current = 1
    if (!timing && multiplier.current === 1) {
      directPlan.current = null
      return
    }
    // Direct bypasses Web Audio. Apply a temporary factor in the native
    // transport and only tick during an active ramp, never for a whole album.
    let timer
    let ramp = directPlan.current
    if (!ramp || ramp.session !== session || !timing || !ramp.timing || ramp.fade !== fade ||
      Math.abs(ramp.deadline - deadline) >= 280) {
      ramp = { at: now, from: multiplier.current, timing, session, fade, deadline }
      directPlan.current = ramp
    }
    const tick = () => {
      if (session !== native.current()?.session) return
      const current = Date.now()
      const left = (ramp.deadline - current) / 1000
      const value = directSleepGain(ramp, current)
      multiplier.current = value
      native.transientGain(value)
      if (timing && left > fade && value === 1)
        timer = setTimeout(tick, Math.min(2147483647, (left - fade) * 1000 + 1))
      else if ((timing && left > 0) || (!timing && value < 1)) timer = setTimeout(tick, 40)
    }
    tick()
    return () => clearTimeout(timer)
  }, [session, sleep, running, remaining, playId, engine, native, fade])
}

export function useAudioExtras({
  settings, eq, device, direct, change, setEq, localEq, profile, specific,
  volume, beforeMute, active, notice, sleep, playing, loading, elapsed, duration,
  playId, engine, native, analysis, loop, rate,
}) {
  useSleep({ sleep, settings, playing, loading, direct, elapsed, duration,
    active, playId, engine, native, analysis, loop, rate })
  const [soundProfiles, setProfiles] = useState(() => savedProfiles(storedValue('soundProfiles', [])))
  const [undo, setUndo] = useState(null)
  const scope = JSON.stringify([device?.id, specific ? active?.id : null, profile])
  const canUndoSoundProfile = !direct && undo?.scope === scope
  const allowed = () => {
    if (!direct) return true
    notice(say('Сначала завершите WASAPI Direct', 'Stop WASAPI Direct first'))
    return false
  }
  function store(next) {
    setProfiles(next)
    writer.put({ soundProfiles: next })
  }
  function saveSoundProfile(value) {
    const name = profileTitle(value)
    if (!allowed() || !name) return false
    if (soundProfiles.length >= profileLimit) {
      notice(say('Сохранено 32 профиля. Удалите ненужный.', '32 profiles saved. Remove an unused profile.'))
      return false
    }
    if (soundProfiles.some((p) => p.name.toLowerCase() === name.toLowerCase())) {
      notice(say('Такое имя уже занято', 'This name is already in use'))
      return false
    }
    const id = crypto.randomUUID()
    store([...soundProfiles, { id, name, eq: soundSnapshot(eq) }])
    return id
  }
  function replace(next) {
    if (!next || !allowed()) return false
    setUndo({ scope, previous: eq })
    setEq({ ...next, profile: eq.profile })
    return true
  }
  function assignSoundProfile(id) {
    const entry = soundProfiles.find((p) => p.id === id)
    if (!entry || !device?.id || !allowed()) return false
    const correction = profile ?? localEq.profile ?? ''
    const assignment = { eq: { ...entry.eq, profile: localEq.profile }, volume: volume || beforeMute }
    change({
      outputs: { ...settings.outputs, [device.id]: correction },
      outputSound: { ...settings.outputSound, [device.id]: assignment },
    })
    setUndo(null)
    notice(specific
      ? say('Сохранено для выхода. Для этой записи выбран отдельный звук.', 'Output saved. This track has its own sound settings.')
      : say('Профиль сохранён для этого выхода', 'Profile saved for this output'))
    return true
  }
  return {
    soundProfiles, saveSoundProfile, assignSoundProfile, canUndoSoundProfile,
    applySoundProfile: (id) => replace(soundProfiles.find((p) => p.id === id)?.eq),
    previewSound: replace,
    undoSoundProfile: () => canUndoSoundProfile && replace(undo.previous),
    removeSoundProfile: (id) => store(soundProfiles.filter((p) => p.id !== id)),
  }
}
