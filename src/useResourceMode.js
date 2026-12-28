import { useEffect, useLayoutEffect, useState } from 'react'
import { resourceReason, startup } from './performanceMeasure.mjs'
import { resetPerformanceSession } from './performanceSession'
import { windowHidden } from './windowMotion'

// Timings are relative to the WebView navigation, not process creation. The
// post-rAF task approximates when the first committed app frame was presented.
export function useResourceMode(settings) {
  const [hint, setHint] = useState()
  const [preview, setPreview] = useState(false)
  const enabled = !settings.eco && (settings.fullscreenSaver === true || settings.batterySaver === true)
  useLayoutEffect(() => {
    let task
    const frame = requestAnimationFrame(() => { task = setTimeout(() => startup.painted(), 0) })
    return () => {
      cancelAnimationFrame(frame)
      clearTimeout(task)
    }
  }, [])
  useEffect(() => {
    startup.interactive()
    return resetPerformanceSession
  }, [])
  useEffect(() => {
    if (!preview) return
    const timer = setTimeout(() => setPreview(false), 10000)
    return () => clearTimeout(timer)
  }, [preview])
  useEffect(() => {
    if (!enabled) {
      setHint(undefined)
      return
    }
    let timer, disposed = false, pending = false
    async function check() {
      if (disposed || pending || windowHidden()) return
      pending = true
      try {
        const value = await window.music.call('resourceHint')
        if (!disposed) setHint((previous) => {
          if (!value || typeof value.battery !== 'boolean' || typeof value.fullscreen !== 'boolean') return null
          if (previous?.battery === value.battery && previous.fullscreen === value.fullscreen) return previous
          return { battery: value.battery, fullscreen: value.fullscreen }
        })
      } catch {
        if (!disposed) setHint(null)
      } finally {
        pending = false
        if (!disposed && !windowHidden()) timer = setTimeout(check, 10000)
      }
    }
    function wake() {
      clearTimeout(timer)
      if (!pending && !windowHidden()) timer = setTimeout(check, 150)
    }
    check()
    window.addEventListener('focus', wake)
    window.addEventListener('blur', wake)
    window.addEventListener('window-zoom-end', wake)
    document.addEventListener('visibilitychange', wake)
    return () => {
      disposed = true
      clearTimeout(timer)
      window.removeEventListener('focus', wake)
      window.removeEventListener('blur', wake)
      window.removeEventListener('window-zoom-end', wake)
      document.removeEventListener('visibilitychange', wake)
    }
  }, [enabled])
  const reason = resourceReason(settings, hint, preview)
  return { reason, preview, setPreview, unavailable: enabled && hint === null }
}
