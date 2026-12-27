import { useId } from 'react'
import { tr } from './uiText.mjs'
import { armDegrees } from './turntable.mjs'
import './turntable.css'

export function Turntable({ p, track, Cover, motion }) {
  const metal = useId()
  const finish = 'url(#' + metal + ')'
  const angle = armDegrees(p.elapsed, p.duration || track.seconds)
  return (
    <button
      type="button"
      className="turntable"
      aria-label={tr(p.playing ? 'Пауза' : 'Слушать') + ' · ' + track.title}
      onClick={() => p.toggle()}
      data-spin={motion && p.playing ? 'on' : 'off'}
      data-static={!motion || undefined}
    >
      <span className="deckInner" aria-hidden="true">
        <span className="discPlatter">
          <span className="discLabel"><Cover item={track} size={200} /></span>
        </span>
        <svg className="tonearm" viewBox="0 0 500 400" fill="none">
          <defs>
            <linearGradient id={metal} x1="0" x2="0" y1="0" y2="1">
              <stop stopColor="#727272" />
              <stop offset=".18" stopColor="#ececec" />
              <stop offset=".32" stopColor="white" />
              <stop offset=".59" stopColor="#999" />
              <stop offset=".8" stopColor="#454545" />
              <stop offset="1" stopColor="#aaa" />
            </linearGradient>
          </defs>
          <circle cx="430" cy="66" r="32" fill={finish} />
          <circle cx="430" cy="66" r="29" fill="#171717" />
          <g className="deckArm" style={{ transform: 'rotate(' + angle + 'deg)' }}>
            <rect x="393" y="60" width="216" height="12" rx="6" fill={finish} />
            <rect x="390" y="53" width="23" height="26" rx="4" fill={finish} />
            <path d="M398 53v26M405 53v26" stroke="#181818" strokeWidth="2" />
            <g transform="translate(626 66) rotate(19)">
              <path d="M-25 -9 H8 V10 H-25 L-29 5 V-5Z" fill="#202020" stroke="#aaa" strokeWidth="1.2" />
              <rect x="-15" y="-6" width="14" height="12" rx="2" fill={finish} />
              <path d="M-8 -7V-27H0" stroke="#eee" strokeWidth="2.4" strokeLinecap="round" />
              <path d="M4 -7V7" stroke="#fff" strokeWidth="2" />
            </g>
          </g>
          <circle cx="430" cy="66" r="20" fill={finish} />
          <circle cx="430" cy="66" r="14" fill="#222" />
          <circle cx="430" cy="66" r="8" fill={finish} />
        </svg>
      </span>
    </button>
  )
}
