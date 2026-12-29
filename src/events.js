import { useEffect, useMemo, useRef, useState } from 'react'
import { call, saved } from './player'
import { artistReleases, uniqueReleases } from './discoveryPlan.mjs'
import { useLyricLibrary, useLyricOverlay } from './lyricLibrary'
import { activeKeys } from './preferences.mjs'
import { windowHidden } from './windowMotion'
export const releaseRepo = 'kyomi-ml/Luma'
// A blank repository used to mean local-only checks. Keep that opt-out on upgrade.
export const automaticUpdates = (settings) =>
  settings.updates === true && [releaseRepo.toLowerCase(), 'kyomi-ml/noctlume'].includes(String(settings.repo).toLowerCase())
// An artist response can be followed by a click before React commits it.
// Both the timer and user actions must see the latest accepted value immediately.
function useFeedState(key, initial) {
  const [stored, save] = saved(key, initial)
  const latest = useRef(stored)
  function update(action) {
    const next = typeof action === 'function' ? action(latest.current) : action
    latest.current = next
    save(next)
  }
  return [stored, update, latest]
}

export function useExperience(settings, p, notice, change) {
  const current = useRef()
  current.current = { settings, p, notice }
  const [hidden, setHidden] = useState(windowHidden)
  const [overlay, setOverlay] = useState(false)
  const lyrics = useLyricLibrary(p, settings, notice, change)
  const [follow, setFollow, followRef] = useFeedState('following', {})
  const [storedAlerts, setAlerts, alertsRef] = useFeedState('news', [])
  const alerts = useMemo(() => uniqueReleases(storedAlerts), [storedAlerts])
  useEffect(() => {
    if (alerts !== storedAlerts && alertsRef.current === storedAlerts) setAlerts(alerts)
  }, [storedAlerts])
  useEffect(() => {
    const show = () => setHidden(windowHidden())
    const handle = window.music.events((event) => {
      if (event === 'window-suspended') show()
      if (event === 'overlayClosed') setOverlay(false)
      if (event === 'remoteExpired') notice('Срок работы пульта истёк')
    })
    document.addEventListener('visibilitychange', show)
    show()
    let busy = false,
      prior
    async function detect() {
      if (busy) return
      busy = true
      try {
        const device = await call('device').catch(() => ({ id: '', name: 'Нет устройства' }))
        if (device.id !== prior) {
          const { p } = current.current
          prior = device.id
          p.setDevice(device)
        }
      } finally {
        busy = false
      }
    }
    detect()
    const timer = setInterval(() => {
      const { p, settings } = current.current
      if (p.playing || settings.pauseDisconnect || Object.keys(settings.outputs || {}).length) detect()
    }, 2200)
    navigator.mediaDevices?.addEventListener('devicechange', detect)
    return () => {
      handle()
      clearInterval(timer)
      navigator.mediaDevices?.removeEventListener('devicechange', detect)
      document.removeEventListener('visibilitychange', show)
    }
  }, [])
  useEffect(() => {
    if (!settings.keysOn) return
    call('hotkeys', activeKeys(settings.keys)).catch((e) => notice(e.message))
    return () => {
      call('hotkeys', {}).catch(() => {})
    }
  }, [settings.keysOn, settings.keys])
  useLyricOverlay(lyrics, overlay)
  const releaseSession = useRef(null)
  async function checkArtists(silent = false) {
    const session = releaseSession.current
    if (!session || session.busy) return
    session.busy = true
    const seen = new Set(uniqueReleases(alertsRef.current).map(a => String(a.id)))
    // A dismissed collaboration must stay dismissed even if the second
    // artist was offline when we first saw it.
    for (const artist of Object.values(followRef.current)) {
      if (Array.isArray(artist?.known)) for (const id of artist.known) seen.add(String(id))
    }
    let total = 0,
      failed = 0
    try {
      for (const [id, artist] of Object.entries(followRef.current)) {
        if (releaseSession.current !== session) return
        if (followRef.current[id] !== artist) continue
        try {
          const info = await call('artist', id, false)
          if (releaseSession.current !== session) return
          if (!info.albums?.length || followRef.current[id] !== artist) continue
          const { fresh, known } = artistReleases(artist, info.albums, seen)
          if (fresh.length) {
            total += fresh.length
            setAlerts((old) => uniqueReleases([...fresh, ...old]).slice(0, 40))
          }
          setFollow((old) =>
            old[id]
              ? {
                  ...old,
                  [id]: {
                    ...artist,
                    known,
                  },
                }
              : old,
          )
        } catch {
          failed++
        }
      }
      if (releaseSession.current !== session) return
      if (total) {
        notice('Новых релизов · ' + total)
      } else if (!silent) notice(failed ? 'Не все артисты доступны' : 'Новых релизов нет')
    } finally {
      session.busy = false
    }
  }
  useEffect(() => {
    releaseSession.current = { busy: false }
    const initial = setTimeout(() => checkArtists(true), 14000),
      timer = setInterval(() => checkArtists(true), 21600000)
    const detach = () => {
      releaseSession.current = null
      clearTimeout(initial)
      clearInterval(timer)
    }
    window.addEventListener('media-detach', detach)
    window.addEventListener('pagehide', detach)
    return () => {
      detach()
      window.removeEventListener('media-detach', detach)
      window.removeEventListener('pagehide', detach)
    }
  }, [])
  return {
    hidden,
    overlay,
    lyrics,
    async toggleOverlay() {
      try {
        await call('overlay', !overlay)
        setOverlay(!overlay)
      } catch (e) {
        notice(e.message)
      }
    },
    follow,
    setFollow,
    alerts,
    setAlerts,
    checkArtists,
  }
}
