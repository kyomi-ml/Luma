import { useId, useLayoutEffect, useRef } from 'react'
import { sizeRail } from './rail'

export function GlassRim() {
  const filterId = useId()
  return (
    <svg style={{ position: 'absolute', width: 0, height: 0 }}>
      <defs>
        <filter id={filterId} x="0%" y="0%" width="100%" height="100%" colorInterpolationFilters="sRGB">
          <feImage width="100%" height="100%" preserveAspectRatio="none" result="rim" />
          <feDisplacementMap
            in="SourceGraphic"
            in2="rim"
            xChannelSelector="R"
            yChannelSelector="G"
            scale="7"
          />
        </filter>
      </defs>
    </svg>
  )
}

// Buttons mounted with a route must not take synchronous snapshots of the new page.
export function PagePill() {
  const ref = useRef<HTMLSpanElement>(null)
  useLayoutEffect(() => {
    const base = ref.current
    const host = base?.parentElement
    if (!base || !host) return
    const observer = new ResizeObserver(([entry]) => {
      const { inlineSize, blockSize } = entry.borderBoxSize[0]
      if (inlineSize && blockSize) sizeRail(base, inlineSize, blockSize)
    })
    observer.observe(host, { box: 'border-box' })
    return () => observer.disconnect()
  }, [])
  return (
    <span aria-hidden data-page-pill="" data-glass-skip="" ref={ref}>
      <GlassRim />
    </span>
  )
}
