import { tr } from './uiText.mjs'
import { useEffect, useState } from 'react'
import { call } from './player'

export function WindowButtons({ mini }) {
  const [active, setActive] = useState(document.hasFocus())
  const [full, setFull] = useState(false)
  const [zoom, setZoom] = useState(false)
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
    if (mini) await call('window', 'restore')
    await call('window', e.altKey && !full ? 'max' : mini ? 'fullscreen' : 'toggleFullscreen')
  }
  return (
    <div className="windowBtns" role="group" aria-label={tr("Управление окном")} data-active={active}>
      <button className="stop" aria-label={tr("Закрыть")} title={tr("Закрыть")} onClick={() => call('window', 'close')}>
        <svg viewBox="0 0 12 12" aria-hidden="true">
          <path d="m3.45 3.45 5.1 5.1m0-5.1-5.1 5.1" />
        </svg>
      </button>
      <button className="hide" aria-label={tr("Свернуть")} title={tr("Свернуть")} onClick={() => call('window', 'min')}>
        <svg viewBox="0 0 12 12" aria-hidden="true">
          <path d="M2.8 6h6.4" />
        </svg>
      </button>
      <button className="expand" title={tr(title)} aria-label={tr(title)} aria-pressed={full} onClick={expand}>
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
