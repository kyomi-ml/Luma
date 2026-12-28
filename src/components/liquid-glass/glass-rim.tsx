import { useId } from 'react'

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
