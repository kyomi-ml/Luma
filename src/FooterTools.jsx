import { useId, useLayoutEffect, useRef, useState } from 'react'
import {
  Check,
  Ellipsis,
  Headphones,
  Info,
  ListMusic,
  Mic2,
  Moon,
  PictureInPicture2,
  SkipForward,
  SlidersVertical,
  Volume2,
  VolumeX,
} from 'lucide-react'
import { IconButton as Icon } from './panels'
import { tr } from './uiText.mjs'
import './footerTools.css'

const narrow = matchMedia('(max-width: 1050px)')

function MoreTools({ actions }) {
  const id = useId()
  const root = useRef(null)
  const trigger = useRef(null)
  const menu = useRef(null)
  const [open, setOpen] = useState(false)
  const items = () => [...menu.current.querySelectorAll('button:enabled')]

  function close() {
    trigger.current.focus({ preventScroll: true })
    setOpen(false)
  }
  useLayoutEffect(() => {
    if (!open) return
    const dismiss = (e) => {
      if (!root.current.contains(e.target)) setOpen(false)
    }
    const hide = () => setOpen(false)
    document.addEventListener('pointerdown', dismiss, true)
    window.addEventListener('blur', hide)
    return () => {
      document.removeEventListener('pointerdown', dismiss, true)
      window.removeEventListener('blur', hide)
    }
  }, [open])
  // The spoken intro can end while its menu item has focus.
  useLayoutEffect(() => {
    if (open && !menu.current.contains(document.activeElement)) {
      items()
        .at(open === 'last' ? -1 : 0)
        ?.focus()
    }
  }, [open, actions.length])

  function navigate(e) {
    if (e.altKey || e.ctrlKey || e.metaKey) return
    if (open && e.key === 'Tab') {
      close() // Let native Tab continue from the trigger in either direction.
      return
    }
    if (!open && !['ArrowUp', 'ArrowDown'].includes(e.key)) return
    if (!['ArrowUp', 'ArrowDown', 'Home', 'End', 'Escape'].includes(e.key)) return
    e.preventDefault()
    e.stopPropagation()
    if (!open) return setOpen(e.key === 'ArrowUp' ? 'last' : 'first')
    if (e.key === 'Escape') return close()
    const choices = items()
    const index = choices.indexOf(document.activeElement)
    const next = index + (e.key === 'ArrowUp' ? -1 : 1)
    choices.at(e.key === 'Home' ? 0 : e.key === 'End' ? -1 : next % choices.length)?.focus()
  }

  return (
    <div
      className="footerMore"
      ref={root}
      onKeyDown={navigate}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) setOpen(false)
      }}
    >
      <Icon
        ref={trigger}
        title={tr('Ещё')}
        icon={Ellipsis}
        active={open || actions.some((action) => action.active)}
        aria-haspopup="menu"
        aria-expanded={!!open}
        aria-controls={open ? id : undefined}
        onClick={() => setOpen(open ? false : 'first')}
      />
      {open && (
        <div ref={menu} className="footerToolsMenu panel" id={id} role="menu" aria-label={tr('Ещё')}>
          {actions.map(({ id, title, icon: Glyph, active, filled, disabled, onClick }) => (
            <button
              key={id}
              type="button"
              role="menuitem"
              tabIndex={-1}
              data-player-tool={id}
              disabled={disabled}
              aria-current={active || undefined}
              onClick={() => {
                close()
                onClick()
              }}
            >
              <Glyph aria-hidden="true" fill={filled ? 'currentColor' : 'none'} />
              {title}
              {active && <Check aria-hidden="true" />}
            </button>
          ))}
        </div>
      )}
    </div>
  )
}

export function FooterTools({ p, now, drawer, inspect, show, configure, onMini }) {
  const tools = useRef(null)
  const restore = useRef(null)
  const [compact, setCompact] = useState(narrow.matches)
  useLayoutEffect(() => {
    function resize() {
      const current = document.activeElement
      if (tools.current.contains(current) && current.matches('[data-player-tool], [aria-haspopup="menu"]')) {
        restore.current = current.dataset.playerTool || 'lyrics'
      }
      setCompact(narrow.matches)
    }
    narrow.addEventListener('change', resize)
    return () => narrow.removeEventListener('change', resize)
  }, [])
  useLayoutEffect(() => {
    if (!restore.current) return
    const target = compact ? '[aria-haspopup="menu"]' : '[data-player-tool="' + restore.current + '"]:enabled'
    const button =
      tools.current.querySelector(target) || tools.current.querySelector('[data-player-tool]:enabled')
    button?.focus({ preventScroll: true })
    restore.current = null
  }, [compact])

  const actions = [
    {
      id: 'lyrics',
      title: tr('Текст песни'),
      icon: Mic2,
      active: drawer === 'lyrics',
      disabled: !now,
      onClick: () => inspect('lyrics'),
    },
    {
      id: 'info',
      title: tr('О треке'),
      icon: Info,
      active: drawer === 'info',
      disabled: !now,
      onClick: () => inspect('info'),
    },
    {
      id: 'sleep',
      title: tr('Таймер сна'),
      icon: Moon,
      active: !!p.sleep,
      filled: !!p.sleep,
      onClick: () => show({ kind: 'sleep' }),
    },
    { id: 'dj', title: tr('Диджей'), icon: Headphones, onClick: () => show({ kind: 'dj' }) },
  ]
  if (window.speechSynthesis?.speaking) {
    actions.unshift({
      id: 'skip',
      title: tr('Пропустить вступление'),
      icon: SkipForward,
      onClick: () => speechSynthesis.cancel(),
    })
  }
  const eq = { id: 'eq', title: tr('Эквалайзер'), icon: SlidersVertical, onClick: () => configure('eq') }
  const quick = ({ id, ...props }) => <Icon key={id} data-player-tool={id} {...props} />

  return (
    <div ref={tools} className={'hrow tools' + (compact ? ' compactTools' : '')}>
      {compact ? <MoreTools actions={[...actions, eq]} /> : actions.map(quick)}
      <Icon
        title={tr('Очередь')}
        icon={ListMusic}
        active={drawer === 'queue'}
        onClick={() => inspect('queue')}
      />
      {!compact && quick(eq)}
      <Icon title={tr('Звук')} icon={p.volume ? Volume2 : VolumeX} onClick={p.toggleMute} />
      <input
        aria-label={tr('Громкость')}
        type="range"
        min="0"
        max="1"
        step=".01"
        value={p.volume}
        onChange={(e) => p.setVolume(+e.target.value)}
        style={{ '--fill': p.volume * 100 + '%' }}
      />
      <Icon title={tr('Мини-плеер')} icon={PictureInPicture2} data-mini-button="" onClick={onMini} />
    </div>
  )
}
