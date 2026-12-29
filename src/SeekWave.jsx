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
              <pattern id={pattern} patternUnits="userSpaceOnUse" width="24" height="24">
                <path d="M-6 14.35 C-1.5 14.35 1.5 9.65 6 9.65 S13.5 14.35 18 14.35 S25.5 9.65 30 9.65" stroke="white" fill="none" strokeWidth="1.55" />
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
