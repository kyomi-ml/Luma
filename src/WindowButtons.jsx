import { tr } from './uiText.mjs'
import { useEffect, useRef, useState } from 'react'
import { call } from './player'

export function WindowButtons() {
  const controls = useRef(null)
  const [active, setActive] = useState(document.hasFocus())
  const [full, setFull] = useState(false)
  const [zoom, setZoom] = useState(false)
  useEffect(() => {
    const group = controls.current
    const buttons = [...group.children]
    const reduced = matchMedia('(prefers-reduced-motion: reduce)')
    const radius = 52
    let bounds,
      frame,
      x,
      y,
      near = false
    function clear() {
      if (!near) return
      cancelAnimationFrame(frame)
      frame = null
      near = false
      for (const button of buttons) button.style.removeProperty('--dot-scale')
    }
    function reset() {
      bounds = null
      clear()
    }
    function paint() {
      frame = null
      if (!bounds) return
      // The hit targets stay fixed, so the enlarged discs never feed back into the distance.
      const { left, top, width, height } = bounds
      for (const [i, button] of buttons.entries()) {
        const dx = x - left - ((i + 0.5) * width) / buttons.length
        const dy = y - top - height / 2
        const t = Math.max(0, 1 - Math.hypot(dx, dy) / radius)
        const scale = 1 + 0.4 * t * t * (3 - 2 * t)
        const value = scale.toFixed(3)
        if (button.style.getPropertyValue('--dot-scale') !== value)
          button.style.setProperty('--dot-scale', value)
      }
    }
    function move(event) {
      if (
        event.pointerType === 'touch' ||
        reduced.matches ||
        !document.hasFocus() ||
        document.documentElement.hasAttribute('data-window-zoom')
      )
        return
      x = event.clientX
      y = event.clientY
      // Measure just once per layout. Distant movements schedule no work.
      bounds ??= group.getBoundingClientRect()
      if (
        x > bounds.right + radius ||
        y > bounds.bottom + radius ||
        x < bounds.left - radius ||
        y < bounds.top - radius
      )
        return clear()
      near = true
      frame ??= requestAnimationFrame(paint)
    }
    const observer = new ResizeObserver(reset)
    observer.observe(group)
    reduced.addEventListener('change', reset)
    window.addEventListener('pointermove', move, { passive: true })
    window.addEventListener('resize', reset)
    window.addEventListener('window-zoom-start', reset)
    window.addEventListener('blur', reset)
    window.addEventListener('pointercancel', reset)
    document.documentElement.addEventListener('pointerleave', reset)
    return () => {
      reset()
      observer.disconnect()
      reduced.removeEventListener('change', reset)
      window.removeEventListener('pointermove', move)
      window.removeEventListener('resize', reset)
      window.removeEventListener('window-zoom-start', reset)
      window.removeEventListener('blur', reset)
      window.removeEventListener('pointercancel', reset)
      document.documentElement.removeEventListener('pointerleave', reset)
    }
  }, [])
  useEffect(() => {
    const focused = () => {
      setActive(document.hasFocus())
      setZoom(false)
    }
    const option = (e) => setZoom(e.altKey)
    let synced = false
    const off = window.music.events((event, value) => {
      if (event === 'fullscreen') {
        synced = true
        setFull(value)
      }
    })
    window.__TAURI__.window
      .getCurrentWindow()
      .isFullscreen()
      .then((value) => {
        if (!synced) setFull(value)
      })
      .catch(() => {})
    window.addEventListener('focus', focused)
    window.addEventListener('blur', focused)
    window.addEventListener('keydown', option)
    window.addEventListener('keyup', option)
    return () => {
      synced = true
      off()
      window.removeEventListener('focus', focused)
      window.removeEventListener('blur', focused)
      window.removeEventListener('keydown', option)
      window.removeEventListener('keyup', option)
    }
  }, [])
  const title = full ? 'Выйти из полноэкранного режима' : zoom ? 'Развернуть' : 'Во весь экран'
  const expand = async (e) => {
    await call('window', e.altKey && !full ? 'max' : 'toggleFullscreen')
  }
  return (
    <div
      className="windowBtns"
      ref={controls}
      role="group"
      aria-label={tr('Управление окном')}
      data-active={active}
    >
      <button
        className="stop"
        aria-label={tr('Закрыть')}
        title={tr('Закрыть')}
        onClick={() => call('window', 'close')}
      >
        <svg viewBox="0 0 12 12" aria-hidden="true">
          <path d="m3.45 3.45 5.1 5.1m0-5.1-5.1 5.1" />
        </svg>
      </button>
      <button
        className="hide"
        aria-label={tr('Свернуть')}
        title={tr('Свернуть')}
        onClick={() => call('window', 'min')}
      >
        <svg viewBox="0 0 12 12" aria-hidden="true">
          <path d="M2.8 6h6.4" />
        </svg>
      </button>
      <button
        className="expand"
        title={tr(title)}
        aria-label={tr(title)}
        aria-pressed={full}
        onClick={expand}
      >
        <svg viewBox="0 0 12 12" aria-hidden="true">
          {zoom && !full ? (
            <path d="M2.8 6h6.4M6 2.8v6.4" />
          ) : (
            <path
              stroke="none"
              fill="currentColor"
              d={full ? 'M2.2 6.7h4.5V2.2ZM9.8 5.3H5.3v4.5Z' : 'M3 3h4.7L3 7.7ZM9 9H4.3L9 4.3Z'}
            />
          )}
        </svg>
      </button>
    </div>
  )
}
