import { tr } from './uiText.mjs'
import { useImperativeHandle, useLayoutEffect, useRef, useState } from 'react'
import { keyboardSlot, trackRange, trackSlot } from './trackRange.mjs'

export function TrackWindow({ items, control, children }) {
  if (items.length < 100)
    return <div className="trackRows">{items.map((item, index) => children(item, index))}</div>
  return <Windowed items={items} control={control} render={children} />
}

function Windowed({ items, control, render }) {
  const host = useRef(null)
  const count = items.length
  const [range, setRange] = useState({ start: 0, end: 24, pitch: 56 })
  const [pinned, pin] = useState(-1)
  const [pending, requestFocus] = useState(null)

  function geometry() {
    const list = host.current
    const main = list.closest('main')
    return {
      main,
      top: main.getBoundingClientRect().top - list.getBoundingClientRect().top,
      height: main.clientHeight,
      pitch: list.firstElementChild?.getBoundingClientRect().height || 56,
    }
  }
  function sync() {
    const { top, height, pitch } = geometry()
    const { start, end } = trackRange(count, top, height, pitch)
    setRange((old) =>
      old.start === start && old.end === end && old.pitch === pitch ? old : { start, end, pitch },
    )
  }
  useLayoutEffect(() => {
    const main = host.current.closest('main')
    const observer = new ResizeObserver(sync)
    observer.observe(main)
    observer.observe(host.current)
    main.addEventListener('scroll', sync, { passive: true })
    sync()
    return () => {
      main.removeEventListener('scroll', sync)
      observer.disconnect()
    }
  }, [count])

  function moveFocus(index, button, restore = false) {
    const { main, top, pitch, height } = geometry()
    if (!restore) {
      const y = index * pitch
      if (y < top) main.scrollTop += y - top
      else if (y + pitch > top + height) main.scrollTop += y + pitch - top - height
    }
    sync()
    pin(index)
    requestFocus({ index, button })
  }
  useLayoutEffect(() => {
    if (!pending) return
    const row = host.current.querySelector('[data-slot="' + pending.index + '"]')
    const target = row?.querySelectorAll('button')[pending.button]
    const button = target && !target.disabled ? target : row?.querySelector('button:enabled')
    button?.focus({ preventScroll: true })
  }, [pending])
  useImperativeHandle(control, () => ({
    first: () => moveFocus(0, 0),
    restore({ anchor, top, focus }) {
      const { main, top: current, pitch } = geometry()
      main.scrollTop = anchor
        ? main.scrollTop - current + trackSlot(items, anchor) * pitch - anchor.offset
        : top
      if (focus && !focus.filter) moveFocus(trackSlot(items, focus), focus.button, true)
      else sync()
    },
  }))

  function onKeyDown(event) {
    if (event.ctrlKey || event.altKey || event.metaKey) return
    const row = event.target.closest('[data-slot]')
    if (!row) return
    const index = Number(row.dataset.slot)
    const buttons = [...row.querySelectorAll('button')]
    const button = buttons.indexOf(event.target)
    if (event.key === 'Tab') {
      const enabled = buttons.filter((b) => !b.disabled)
      if (event.target !== enabled.at(event.shiftKey ? 0 : -1)) return
      const next = index + (event.shiftKey ? -1 : 1)
      if (next < 0 || next >= count) return
      event.preventDefault()
      moveFocus(next, event.shiftKey ? buttons.length - 1 : 0)
      return
    }
    const main = host.current.closest('main')
    const next = keyboardSlot(event.key, index, count, main.clientHeight, range.pitch)
    if (next === null) return
    event.preventDefault()
    moveFocus(next, button)
  }
  const slots = []
  for (let i = range.start; i < Math.min(count, range.end); i++) slots.push(i)
  // Keep the focused control mounted even if the user scrolls past it with the mouse.
  if (pinned >= 0 && pinned < count) {
    if (pinned < range.start) slots.unshift(pinned)
    else if (pinned >= range.end) slots.push(pinned)
  }
  return (
    <div
      className="trackRows"
      role="list"
      aria-label={tr("Треки")}
      ref={host}
      style={{ position: 'relative', height: count * range.pitch, overflowAnchor: 'none' }}
      onKeyDown={onKeyDown}
      onFocusCapture={(e) => pin(Number(e.target.closest('[data-slot]').dataset.slot))}
      onBlurCapture={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) pin(-1)
      }}
    >
      {slots.map((index) =>
        render(items[index], index, {
          role: 'listitem',
          'aria-setsize': count,
          'aria-posinset': index + 1,
          'data-slot': index,
          style: {
            position: 'absolute',
            insetInline: 0,
            top: index * range.pitch,
            height: 'max(56px, 4rem)',
          },
        }),
      )}
    </div>
  )
}
