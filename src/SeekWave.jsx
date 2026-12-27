import { useId } from 'react'
import './seek-wave.css'

// Progress only changes the clipping edge. Both halves share the same running phase.
export function SeekWave({ elapsed, duration, motion, children }) {
  const pattern = useId()
  const fraction = duration > 0 ? Math.max(0, Math.min(1, elapsed / duration)) : 0
  return (
    <div className="waveSeek" data-running={motion || undefined} style={{ '--position': fraction * 100 + '%' }}>
      <svg aria-hidden="true" focusable="false">
        <defs>
          <pattern id={pattern} patternUnits="userSpaceOnUse" width="36" height="24">
            <path d="M-9 16 C-2 16 2 8 9 8 S20 16 27 16 S38 8 45 8" stroke="white" fill="none" strokeWidth="1.8" />
          </pattern>
        </defs>
        <rect width="100%" height="100%" fill={'url(#' + pattern + ')'} />
      </svg>
      {children}
    </div>
  )
}
