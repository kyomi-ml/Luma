import { memo, useEffect, useRef } from 'react'
import { GlassLayer } from './components/liquid-glass/glass-layer'
// One physical lens across unmounted rows and small controls keeps the GL atlas bounded.
export const Surface = memo(function Surface({ motion }) {
  const ref = useRef()
  useEffect(() => {
    if (!motion) return
    const lens = ref.current
    let current, id, hide
    function reset() {
      cancelAnimationFrame(id)
      clearTimeout(hide)
      if (current) current.removeAttribute('data-lit')
      current = null
      lens.style.opacity = '0'
    }
    function enter(e) {
      const next = e.target.closest?.(
        'button,.field,.track,select,input,[role=radio],.panel,.cover,.hero,dialog,.toast',
      )
      if (next === current) return
      reset()
      if (!next || next.disabled || next.closest('[data-glass-host],.windowBtns')) return
      current = next
      id = requestAnimationFrame(() => {
        if (!next.isConnected) return
        next.setAttribute('data-lit', '')
        const rect = next.getBoundingClientRect()
        if (next.closest('dialog') || rect.width * rect.height > 90000 || rect.width < 10) return
        Object.assign(lens.style, {
          left: rect.x + 'px',
          top: rect.y + 'px',
          width: rect.width + 'px',
          height: rect.height + 'px',
          borderRadius: getComputedStyle(next).borderRadius || '14px',
          opacity: '.28',
        })
        lens.dispatchEvent(new Event('glass-measure'))
      })
    }
    function press() {
      if (current)
        lens.animate(
          [
            { scale: '1', opacity: 0.35 },
            { scale: '.91 1.04', opacity: 0.54 },
            { scale: '1.045 .96' },
            { scale: '1', opacity: 0.28 },
          ],
          { duration: 380, easing: 'ease-out' },
        )
    }
    const listeners = {
      click: () => {
        clearTimeout(hide)
        hide = setTimeout(() => {
          if (current && !current.isConnected) reset()
        }, 0)
      },
      pointerover: enter,
      focusin: enter,
      pointerdown: press,
      scroll: reset,
      pointercancel: reset,
    }
    for (const [k, fn] of Object.entries(listeners)) document.addEventListener(k, fn, true)
    window.addEventListener('blur', reset)
    window.addEventListener('resize', reset)
    document.documentElement.addEventListener('pointerleave', reset)
    return () => {
      reset()
      for (const [k, fn] of Object.entries(listeners)) document.removeEventListener(k, fn, true)
      window.removeEventListener('blur', reset)
      window.removeEventListener('resize', reset)
      document.documentElement.removeEventListener('pointerleave', reset)
    }
  }, [motion])
  return motion ? (
    <div ref={ref} className="sharedLens" data-glass-host="">
      <GlassLayer material="clear" tint={0.35} swell={false} pull={false} backdrop=".fabric" />
    </div>
  ) : null
})
