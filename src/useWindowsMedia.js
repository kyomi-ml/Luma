import { useLayoutEffect, useRef } from 'react'
import { coverUrl } from './host'
import { sampleCover } from './coverSample'
import { browserControls, createMediaBridge } from './windowsMedia.mjs'

function browserFallback() {
  try { return browserControls(navigator.mediaSession, window.MediaMetadata) }
  catch { return browserControls() }
}

async function thumbnail(url, signal) {
  const img = await sampleCover(coverUrl(url), signal)
  const canvas = document.createElement('canvas')
  canvas.width = canvas.height = 256
  const side = Math.min(img.naturalWidth, img.naturalHeight)
  canvas.getContext('2d').drawImage(img, (img.naturalWidth - side) / 2, (img.naturalHeight - side) / 2,
    side, side, 0, 0, 256, 256)
  const blob = await new Promise(resolve => canvas.toBlob(resolve, 'image/png'))
  if (!blob || signal.aborted || blob.size > 320 * 1024) return
  const reader = new FileReader()
  return new Promise(resolve => {
    reader.onloadend = () => resolve(reader.result?.split(',')[1])
    reader.readAsDataURL(blob)
  })
}

export function useWindowsMedia(player, settings, epoch, line) {
  const ref = useRef()
  useLayoutEffect(() => {
    const bridge = createMediaBridge({
      call: (method, value) => window.music.call(method, value),
      browser: browserFallback(),
      thumbnail,
    })
    ref.current = bridge
    const off = window.music.events((name, data) => {
      if (name === 'media-control') bridge.command(data)
    })
    return () => {
      off()
      bridge.dispose()
    }
  }, [])
  useLayoutEffect(() => { ref.current.sync(player, settings, epoch, line) })
}
