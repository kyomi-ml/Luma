import { useEffect, useRef, useState } from 'react'
import { storedValue, writer } from './storage.mjs'
import { profileLimit, profileTitle, savedProfiles, soundSnapshot, soundText as say } from './soundProfiles.mjs'
import { sleepWindow } from './sleepFade.mjs'
import { keepsAlbumEdges, playRate } from './soundPlan.mjs'

function useSleep({ sleep, settings, playing, loading, elapsed, duration,
  active, playId, engine, analysis, rate: requestedRate }) {
  const plan = useRef(null)
  useEffect(() => () => {
    if (plan.current) engine.sleepFade(null)
    plan.current = null
  }, [engine])
  const fade = settings.sleepFade ?? 5
  const running = playing && !loading
  const track = sleep === 'track' && running
  const position = track ? elapsed : 0
  const length = track ? duration : 0
  const rate = requestedRate ?? playRate(settings)
  const info = track && !keepsAlbumEdges(active, settings) ? analysis?.current : null
  const trim = settings.trimLong ? info?.outro : settings.skipSilence ? info?.last : null
  const end = trim > 0 && trim < length && length > 8 ? trim : length
  const remaining = track && end ? Math.max(0, end - position) / rate : null
  useEffect(() => {
    const now = Date.now()
    const deadline = remaining != null ? now + remaining * 1000 : sleep
    const timing = running && sleepWindow(deadline, now, fade)
    if (!timing && !plan.current) return
    // Re-arm only on a seek, resume, playback rate or timer change. Ordinary
    // position notifications must not keep restarting the automation curve.
    if (timing && plan.current?.playId === playId && plan.current.fade === fade &&
      Math.abs(plan.current.deadline - deadline) < 280) return
    engine.sleepFade(timing || null)
    plan.current = timing ? { deadline, playId, fade } : null
  }, [sleep, running, remaining, playId, engine, fade])
}

export function useAudioExtras({
  settings, eq, device, change, setEq, localEq, profile, specific,
  volume, beforeMute, active, notice, sleep, playing, loading, elapsed, duration,
  playId, engine, analysis, rate,
}) {
  useSleep({ sleep, settings, playing, loading, elapsed, duration,
    active, playId, engine, analysis, rate })
  const [soundProfiles, setProfiles] = useState(() => savedProfiles(storedValue('soundProfiles', [])))
  const [undo, setUndo] = useState(null)
  const scope = JSON.stringify([device?.id, specific ? active?.id : null, profile])
  const canUndoSoundProfile = undo?.scope === scope
  function store(next) {
    setProfiles(next)
    writer.put({ soundProfiles: next })
  }
  function saveSoundProfile(value) {
    const name = profileTitle(value)
    if (!name) return false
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
    if (!next) return false
    setUndo({ scope, previous: eq })
    setEq({ ...next, profile: eq.profile })
    return true
  }
  function assignSoundProfile(id) {
    const entry = soundProfiles.find((p) => p.id === id)
    if (!entry || !device?.id) return false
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
