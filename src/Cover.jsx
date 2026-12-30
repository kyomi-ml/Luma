import { useLayoutEffect, useRef, useState } from 'react'
import { Disc3 } from 'lucide-react'
import { coverUrl } from './host'
import { coverQueue } from './coverQueue.mjs'
import { windowHidden } from './windowMotion'

// Share two viewport observers across a virtual list instead of measuring rows
// on every scroll. WebViews without scrollMargin simply fetch fewer neighbours.
const views = new WeakMap()
let visible, nearby
function observe(node, show) {
  function callback(key) {
    return (entries) => {
      for (const entry of entries) {
        const view = views.get(entry.target)
        if (!view) continue
        view[key] = entry.isIntersecting
        // The wider observer may run first. Wait for the initial visibility
        // pass before filling decode slots with offscreen neighbours.
        if (view.visible === undefined) continue
        view.show(view.visible ? 'visible' : view.nearby ? 'near' : '')
      }
    }
  }
  visible ??= new IntersectionObserver(callback('visible'))
  nearby ??= new IntersectionObserver(callback('nearby'), { rootMargin: '220px 0px', scrollMargin: '220px 0px' })
  views.set(node, { show })
  visible.observe(node)
  nearby.observe(node)
  return () => {
    views.delete(node)
    visible.unobserve(node)
    nearby.unobserve(node)
  }
}

export function useCoverVisibility() {
  useLayoutEffect(() => {
    const sync = () => coverQueue.pause(windowHidden() || document.documentElement.hasAttribute('data-window-zoom'))
    sync()
    document.addEventListener('visibilitychange', sync)
    window.addEventListener('window-zoom-start', sync)
    window.addEventListener('window-zoom-end', sync)
    return () => {
      document.removeEventListener('visibilitychange', sync)
      window.removeEventListener('window-zoom-start', sync)
      window.removeEventListener('window-zoom-end', sync)
      coverQueue.reset()
    }
  }, [])
}

export function Cover({ item, size = 100, current = false }) {
  const ref = useRef()
  const original = coverUrl(item?.cover)
  const src = original && /^https:\/\/avatars\.yandex\.(net|ru)\//i.test(original)
    ? original.replace(/\/400x400$/, '/' + size + 'x' + size)
    : original
  const [ready, set] = useState(null)
  useLayoutEffect(() => {
    if (!src) return
    const node = ref.current
    let subscription, stop
    const deliver = (image) => set(image ? { src, display: image.src } : null)
    function show(rank) {
      if (!rank) {
        subscription?.release()
        subscription = undefined
        set(null)
      } else if (subscription) subscription.update(rank)
      else subscription = coverQueue.watch(src, original, rank, deliver)
    }
    // A turntable label is hidden until it has artwork, so it cannot depend
    // on a positive viewport intersection to request the current cover.
    if (current || node.closest('.roomInfo, .discLabel')) show('current')
    else stop = observe(node, show)
    return () => {
      stop?.()
      subscription?.release()
    }
  }, [src, original, current])
  return (
    <span ref={ref} className={'cover ' + (['artist', 'localArtist'].includes(item?.kind) ? 'artist' : '')}>
      {src && src === ready?.src ? (
        <img key={src} src={ready.display} alt="" decoding="async" draggable="false" onError={() => set(null)} />
      ) : <Disc3 />}
    </span>
  )
}
