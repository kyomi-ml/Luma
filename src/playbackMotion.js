import { useLayoutEffect, useRef } from 'react'
import { engine } from './player'

// Media events arrive much less often than display frames. Let the compositor
// interpolate between them, with the transport remaining the only time source.
export function usePlayhead(p, duration, motion, animate) {
  const node = useRef(null)
  const running = motion && p.playing && !p.loading && Number.isFinite(duration) && duration > 0
  useLayoutEffect(() => {
    if (!running) return
    const animations = animate(node.current, { duration: duration * 1000, fill: 'both', easing: 'linear' })
    const audio = engine.current
    function sync(seconds, rate, paused) {
      if (!Number.isFinite(seconds)) return
      const time = Math.max(0, Math.min(duration, seconds)) * 1000
      const first = animations[0]
      const now = performance.now()
      // Avoid repeatedly restarting accelerated animations for clock noise.
      if (
        !paused &&
        first.playState === 'running' &&
        first.playbackRate === rate &&
        first.startTime != null &&
        Math.abs((now - first.startTime) * rate - time) < 40
      )
        return
      for (const animation of animations) {
        if (paused || !(rate > 0)) {
          animation.pause()
          animation.currentTime = time
        } else {
          animation.playbackRate = rate
          animation.startTime = now - time / rate
        }
      }
    }
    function follow(event) {
      const paused = audio.paused || audio.seeking || audio.readyState < 3 || event?.type === 'waiting'
      sync(audio.currentTime, audio.playbackRate, paused)
    }
    const events = ['playing', 'pause', 'waiting', 'seeking', 'seeked', 'ratechange', 'timeupdate']
    for (const name of events) audio.addEventListener(name, follow)
    follow()
    return () => {
      for (const name of events) audio.removeEventListener(name, follow)
      for (const animation of animations) animation.cancel()
    }
  }, [running, p.playId, duration, animate])
  return node
}
