// The luminance layer and the Windows session can sample the same current
// cover. Cross-origin failures leave the original, display-only cover intact.
const reads = new Map()

export async function sampleCover(src, signal) {
  signal.throwIfAborted()
  let entry = reads.get(src)
  if (!entry) {
    const image = new Image()
    image.crossOrigin = 'anonymous'
    image.decoding = 'async'
    image.fetchPriority = 'low'
    image.referrerPolicy = 'no-referrer'
    image.src = src
    entry = { image, users: 0 }
    entry.ready = image.decode().finally(() => { entry.done = true })
    reads.set(src, entry)
  }
  entry.users++
  let detached = false
  function detach() {
    if (detached) return
    detached = true
    if (--entry.users === 0) {
      reads.delete(src)
      if (!entry.done) entry.image.removeAttribute('src')
    }
  }
  signal.addEventListener('abort', detach, { once: true })
  try {
    await entry.ready
    signal.throwIfAborted()
    return entry.image
  } finally {
    signal.removeEventListener('abort', detach)
    detach()
  }
}
