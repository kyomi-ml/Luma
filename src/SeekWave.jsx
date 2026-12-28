import { useId } from 'react'
import { usePlayhead } from './playbackMotion'
import './seek-wave.css'

// A double-width mask moves the boundary. Counter-translate the single wave
// underneath, so seeking and changing playback speed never shift its phase.
function progress(mask, timing) {
  return [
    mask.animate({ transform: ['translateX(-50%)', 'translateX(0%)'] }, timing),
    mask.firstElementChild.animate({ transform: ['translateX(100%)', 'translateX(0%)'] }, timing),
  ]
}

export function SeekWave({ p, duration, motion, children }) {
  const pattern = useId()
  const mask = usePlayhead(p, duration, motion, progress)
  const fraction = duration > 0 && Number.isFinite(p.elapsed) ? Math.max(0, Math.min(1, p.elapsed / duration)) : 0
  return (
    <div className="waveSeek" data-running={motion || undefined} style={{ '--position': fraction * 100 + '%' }}>
      <div className="waveMask" ref={mask} aria-hidden="true">
        <div>
          <svg focusable="false">
            <defs>
              <pattern id={pattern} patternUnits="userSpaceOnUse" width="36" height="24">
                <path d="M-9 16 C-2 16 2 8 9 8 S20 16 27 16 S38 8 45 8" stroke="white" fill="none" strokeWidth="1.8" />
              </pattern>
            </defs>
            <rect width="100%" height="100%" fill={'url(#' + pattern + ')'} />
          </svg>
        </div>
      </div>
      {children}
    </div>
  )
}
