import { useEffect, useRef } from 'react'
import { coverUrl } from './host'
export function Ambience({ cover, enabled }) {
  const ref = useRef()
  useEffect(() => {
    const target = ref.current
    target.style.opacity = 0
    if (!enabled || !cover) return
    const image = new Image()
    image.crossOrigin = 'anonymous'
    image.onload = () => {
      try {
        const c = document.createElement('canvas')
        c.width = c.height = 12
        const g = c.getContext('2d', { willReadFrequently: true })
        g.drawImage(image, 0, 0, 12, 12)
        const data = g.getImageData(0, 0, 12, 12).data
        // Album artwork drives brightness only. Keep the glass neutral for every track.
        let light = 0
        for (let i = 0; i < data.length; i += 4)
          light += 0.2126 * data[i] + 0.7152 * data[i + 1] + 0.0722 * data[i + 2]
        const level = Math.round(light / (data.length / 4))
        target.style.setProperty('--tone', 'rgb(' + level + ' ' + level + ' ' + level + ')')
        target.style.opacity = '.075'
      } catch {}
    }
    image.src = coverUrl(cover)
    return () => {
      image.onload = null
    }
  }, [cover, enabled])
  return <div ref={ref} className="ambience" />
}
