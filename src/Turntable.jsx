import { useId } from 'react'
import { Image, ImageOff } from 'lucide-react'
import { GlassTabs } from './components/liquid-glass/glass-tabs'
import { IconButton } from './panels'
import { tr } from './uiText.mjs'
import { armDegrees, finishes } from './turntable.mjs'
import { usePlayhead } from './playbackMotion'
import './turntable.css'

// Preserve the curved travel of the stylus. At this resolution the piecewise
// rotation deviates by less than .02 units in the 500 × 400 deck view box.
const rotation = Array.from({ length: 65 }, (_, i) => 'rotate(' + armDegrees(i, 64) + 'deg)')
function moveArm(arm, timing) {
  return [arm.animate({ transform: rotation }, timing)]
}

export function VinylOptions({ material, artwork, change }) {
  return (
    <div className="vinylOptions">
      <GlassTabs
        aria-label={tr('Материал пластинки')}
        size="sm"
        value={material}
        options={Object.entries(finishes).map(([value, name]) => ({
          value,
          label: tr(name),
          icon: <span className="vinylSwatch" data-finish={value} aria-hidden="true" />,
        }))}
        onValueChange={(vinylFinish) => change({ vinylFinish })}
        highlightClassName="bg-neutral-600"
      />
      <IconButton
        title={tr('Обложка на этикетке')}
        icon={artwork ? Image : ImageOff}
        active={artwork}
        aria-pressed={artwork}
        onClick={() => change({ vinylArtwork: !artwork })}
      />
    </div>
  )
}

export function Turntable({ p, track, Cover, motion, material, artwork }) {
  const metal = useId()
  const finish = 'url(#' + metal + ')'
  const duration = p.duration || track.seconds
  const angle = armDegrees(p.elapsed, duration)
  const arm = usePlayhead(p, duration, motion, moveArm)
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
        <span className="discPlatter" data-finish={material}>
          <span className="discLabel">
            <svg className="vinylStamp" viewBox="0 0 100 100">
              <circle cx="50" cy="50" r="46" stroke="currentColor" fill="none" strokeWidth=".7" />
              <circle cx="50" cy="50" r="17" stroke="currentColor" fill="none" strokeWidth=".7" />
              <text x="50" y="27" textAnchor="middle" fill="currentColor">noctlume</text>
              <path d="M37 78h26M43 82h14" fill="none" stroke="currentColor" strokeWidth="1.5" />
            </svg>
            {artwork && track.cover && <Cover key={track.cover} item={track} size={200} />}
          </span>
        </span>
        <span className="tonearm">
          <svg viewBox="0 0 500 400" fill="none">
            <defs>
              <linearGradient id={metal} x1="0" x2="0" y1="0" y2="1">
                <stop stopColor="#727272" />
                <stop offset=".32" stopColor="white" />
                <stop offset=".8" stopColor="#454545" />
                <stop offset="1" stopColor="#aaa" />
              </linearGradient>
            </defs>
            <circle cx="430" cy="66" r="32" fill={finish} />
            <circle cx="430" cy="66" r="29" fill="#171717" />
          </svg>
          <svg
            ref={arm}
            className="deckArm"
            viewBox="370 16 300 100"
            fill="none"
            style={{ transform: 'rotate(' + angle + 'deg)' }}
          >
            <rect x="393" y="60" width="216" height="12" rx="6" fill={finish} />
            <rect x="390" y="53" width="23" height="26" rx="4" fill={finish} />
            <path d="M398 53v26M405 53v26" stroke="#181818" strokeWidth="2" />
            <g transform="translate(626 66) rotate(19)">
              <path d="M-25 -9 H8 V10 H-25 L-29 5 V-5Z" fill="#202020" stroke="#aaa" strokeWidth="1.2" />
              <rect x="-15" y="-6" width="14" height="12" rx="2" fill={finish} />
              <path d="M-8 -7V-27H0" stroke="#eee" strokeWidth="2.4" strokeLinecap="round" />
              <path d="M4 -7V7" stroke="#fff" strokeWidth="2" />
            </g>
          </svg>
          <svg viewBox="0 0 500 400" fill="none">
            <circle cx="430" cy="66" r="20" fill={finish} />
            <circle cx="430" cy="66" r="14" fill="#222" />
            <circle cx="430" cy="66" r="8" fill={finish} />
          </svg>
        </span>
      </span>
    </button>
  )
}
