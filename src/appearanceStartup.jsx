import { useEffect, useLayoutEffect, useState } from 'react'
import { X } from 'lucide-react'
import manifest from '../package.json' with { type: 'json' }
import { Button, IconButton } from './panels'
import { windowHidden } from './windowMotion'
import { releaseDue } from './appearance.mjs'
import { lookText as text } from './appearanceText.mjs'

// This marker belongs to the WebView, not the listener or the SQL profile.
// The common path writes it once before the shader and clears it on paint.
const probeKey = 'noctlume.fabric-start'
function failures() {
  try {
    return Math.min(2, Math.max(0, Number(localStorage.getItem(probeKey)) || 0))
  } catch {
    return 0
  }
}
function remember(n) {
  try {
    if (n) localStorage.setItem(probeKey, String(n))
    else localStorage.removeItem(probeKey)
  } catch {}
}

export function useGraphicsRecovery(enabled, change) {
  const [blocked, block] = useState(() => failures() >= 2)
  const safe = blocked && enabled
  useLayoutEffect(() => {
    if (!enabled || safe) return
    const prior = failures()
    let active = false
    let finished = false
    function begin() {
      if (finished || active || windowHidden()) return
      active = true
      remember(prior + 1)
    }
    function ready(event) {
      if (finished || !event.target.matches?.('.fabric canvas')) return
      finished = true
      if (!event.target.hidden) remember(0)
      else if (active && prior >= 1) block(true)
    }
    function hide() {
      // Exiting normally before a first paint is not a GPU crash.
      if (active && !finished) {
        remember(prior)
        active = false
      }
    }
    begin()
    const off = window.music.events((name) => {
      if (name === 'window-suspended') begin()
    })
    document.addEventListener('visibilitychange', begin)
    document.addEventListener('fabric-ready', ready)
    window.addEventListener('pagehide', hide)
    return () => {
      hide()
      off()
      document.removeEventListener('visibilitychange', begin)
      document.removeEventListener('fabric-ready', ready)
      window.removeEventListener('pagehide', hide)
    }
  }, [enabled, safe])
  function resolve(keep) {
    if (keep) change({ backgroundMotion: false })
    remember(0)
    block(false)
  }
  return { safe, resolve }
}

export function startupProgress(root) {
  let status = 'profile'
  let shown = false
  function render() {
    shown = true
    root.render(
      <div className="libraryStatus" role="status" data-startup-stage={status}>
        <img src="/icon.png" alt="" width="68" height="68" />
        <strong>noctlume</strong>
        <p>{text(status === 'library' ? 'libraryStage' : status)}</p>
      </div>,
    )
  }
  const timer = setTimeout(render, 450)
  return {
    stage(value) {
      status = value
      if (shown) render()
    },
    done: () => clearTimeout(timer),
  }
}

export function OutputStatus({ device }) {
  const [delayed, setDelayed] = useState(false)
  useEffect(() => {
    if (device) return
    const timer = setTimeout(() => setDelayed(true), 1500)
    return () => clearTimeout(timer)
  }, [device])
  return (
    !device &&
    delayed && (
      <p className="startupOutput" role="status">
        {text('device')}
      </p>
    )
  )
}

export function StartupOffer({ look }) {
  if (look.recovery.safe)
    return (
      <section className="appearanceOffer panel" role="status">
        <div className="grow">
          <strong>{text('safeTitle')}</strong>
          <p>{text('safeNote')}</p>
        </div>
        <Button onClick={() => look.recovery.resolve(true)}>{text('keep')}</Button>
        <button className="link" onClick={() => look.recovery.resolve(false)}>
          {text('retry')}
        </button>
      </section>
    )
  if (!look.offer) return null
  return (
    <section className="appearanceOffer panel">
      <span className="grow">{text('guideNote')}</span>
      <Button onClick={() => look.open()}>{text('guide')}</Button>
      <button className="link" onClick={() => look.setOffer(false)}>
        {text('later')}
      </button>
    </section>
  )
}

export function ReleaseHighlights({ go, inspect, onClose }) {
  function open(destination) {
    onClose?.()
    if (destination === 'queue') return inspect('queue')
    go(destination === 'look' ? { kind: 'settings', tab: 'look' } : 'home')
  }
  return (
    <section className="releaseHighlights panel">
      <strong>
        {text('whatsNew')} · {manifest.version}
      </strong>
      <div className="hrow actions">
        <button className="link" onClick={() => open('home')}>
          {text('newDiscovery')}
        </button>
        <button className="link" onClick={() => open('queue')}>
          {text('newQueue')}
        </button>
        <button className="link" onClick={() => open('look')}>
          {text('newLooks')}
        </button>
      </div>
      {onClose && <IconButton title={text('close')} icon={X} onClick={onClose} />}
    </section>
  )
}

export function NewRelease({ settings, change, firstLaunch, go, inspect }) {
  const [show, setShow] = useState(() => releaseDue(settings.releaseSeen, manifest.version, firstLaunch))
  useEffect(() => {
    if (manifest.version !== settings.releaseSeen) change({ releaseSeen: manifest.version })
  }, [])
  if (!show) return null
  return <ReleaseHighlights go={go} inspect={inspect} onClose={() => setShow(false)} />
}
