import { useEffect, useRef } from 'react'
import { coverUrl } from './host'
import { sampleCover } from './coverSample'

export function Ambience({ cover, enabled }) {
  const ref = useRef()
  useEffect(() => {
    const target = ref.current
    if (!enabled || !cover) {
      target.style.opacity = '0'
      return
    }
    let disposed = false,
      image
    const request = new AbortController()
    function stop() {
      document.removeEventListener('visibilitychange', read)
      window.removeEventListener('window-zoom-end', read)
    }
    function deferred() {
      if (!document.hidden && !document.documentElement.hasAttribute('data-window-zoom')) return false
      document.addEventListener('visibilitychange', read)
      window.addEventListener('window-zoom-end', read)
      return true
    }
    async function read() {
      if (deferred()) return
      stop()
      try {
        if (!image) {
          image = await sampleCover(coverUrl(cover), request.signal)
          if (disposed || deferred()) return
        }
        const c = document.createElement('canvas')
        c.width = c.height = 12
        const g = c.getContext('2d', { willReadFrequently: true })
        g.drawImage(image, 0, 0, 12, 12)
        const data = g.getImageData(0, 0, 12, 12).data
        let light = 0
        for (let i = 0; i < data.length; i += 4)
          light += 0.2126 * data[i] + 0.7152 * data[i + 1] + 0.0722 * data[i + 2]
        // A white screen blend with scaled opacity is the same neutral tone.
        // Leave the previous value in place until the next cover is decoded.
        target.style.opacity = String((0.075 * Math.round(light / (data.length / 4))) / 255)
      } catch {
        if (!disposed) target.style.opacity = '0'
      }
    }
    read()
    return () => {
      disposed = true
      stop()
      request.abort()
    }
  }, [cover, enabled])
  return <div ref={ref} className="ambience" style={{ '--tone': 'white', opacity: 0 }} />
}
