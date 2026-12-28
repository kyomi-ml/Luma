// The browser owns its HTTP cache. Keep a separate small budget for decoded
// covers held by the app. A visible cover can temporarily exceed that budget.
const priorities = ['near', 'visible', 'current']

async function decodeCover(src, priority, signal) {
  const img = new Image()
  img.decoding = 'async'
  img.fetchPriority = priority === 'current' ? 'high' : priority === 'near' ? 'low' : 'auto'
  const abort = () => img.removeAttribute('src')
  signal.addEventListener('abort', abort, { once: true })
  try {
    img.src = src
    await img.decode()
    return img
  } finally {
    signal.removeEventListener('abort', abort)
  }
}

export function createCoverQueue({
  decode = decodeCover, maxActive = 3, limitBytes = 32 * 1024 * 1024, limitCount = 72,
  retryMs = [600, 1800],
} = {}) {
  const entries = new Map()
  const active = new Set()
  let retainedBytes = 0, retainedCount = 0, evictions = 0, cancellations = 0, failures = 0
  let scheduled = false, paused = false

  function trim() {
    if (retainedBytes <= limitBytes && retainedCount <= limitCount) return
    // First release old entries with no consumers. Then unload offscreen
    // neighbours, which can be requested again once they enter the viewport.
    for (const rank of [-1, 0]) {
      for (const [src, item] of entries) {
        if (!item.image || item.rank !== rank) continue
        retainedBytes -= item.bytes
        retainedCount--
        evictions++
        item.image = null
        if (!item.watchers.size) entries.delete(src)
        else {
          item.deferred = true
          for (const reader of item.watchers.keys()) reader(null)
        }
        if (retainedBytes <= limitBytes && retainedCount <= limitCount) return
      }
    }
  }

  function cancel(item) {
    clearTimeout(item.timer)
    item.timer = null
    if (!active.delete(item)) return
    cancellations++
    item.task.abort()
    item.task = null
  }

  async function load(item) {
    const task = new AbortController()
    item.task = task
    active.add(item)
    const src = item.retries ? item.original : item.src
    let image
    try {
      image = await decode(src, priorities[item.rank], task.signal)
    } catch {
      if (task.signal.aborted) return
    }
    // A cancelled decoder can finish after the same URL has been re-requested.
    if (task.signal.aborted) return
    active.delete(item)
    item.task = null
    if (image) {
      item.image = image
      item.bytes = image.naturalWidth * image.naturalHeight * 4
      retainedBytes += item.bytes
      retainedCount++
      for (const reader of item.watchers.keys()) reader(image)
      trim()
    } else {
      failures++
      if (item.retries < retryMs.length) {
        item.timer = setTimeout(() => {
          item.timer = null
          schedule()
        }, retryMs[item.retries++])
      } else item.failed = true
    }
    schedule()
  }

  function schedule() {
    if (paused || scheduled) return
    scheduled = true
    // Batch the observers from one commit. Fill at most three decode slots.
    queueMicrotask(() => {
      scheduled = false
      while (!paused) {
        let next
        for (const item of entries.values()) {
          if (item.image || item.failed || item.timer || item.task || item.deferred) continue
          if (!next || item.rank > next.rank) next = item
          if (next.rank === 2) break
        }
        if (!next || (next.rank === 0 && retainedBytes >= limitBytes)) return
        if (active.size >= maxActive) {
          let victim
          for (const item of active)
            if (item.rank < next.rank && (!victim || item.rank < victim.rank)) victim = item
          if (!victim) return
          cancel(victim)
        }
        void load(next)
      }
    })
  }

  function watch(src, original, priority, reader) {
    const item = entries.get(src) ?? { src, original, watchers: new Map(), retries: 0 }
    entries.delete(src)
    entries.set(src, item)
    let released = false
    function update(rank) {
      if (released || entries.get(src) !== item) return
      if (rank == null) {
        released = true
        item.watchers.delete(reader)
      } else item.watchers.set(reader, priorities.indexOf(rank))
      item.rank = -1
      for (const value of item.watchers.values()) item.rank = Math.max(value, item.rank)
      if (item.rank > 0) item.deferred = false
      if (!item.watchers.size && !item.image) {
        cancel(item)
        entries.delete(src)
      }
      trim()
      schedule()
    }
    update(priority)
    if (item.image) reader(item.image)
    return { update, release: () => update(null) }
  }
  return {
    watch,
    reset() {
      for (const item of entries.values()) {
        cancel(item)
        item.watchers.clear()
        item.image = null
      }
      entries.clear()
      retainedBytes = retainedCount = evictions = cancellations = failures = 0
    },
    pause(value) {
      paused = value
      if (!paused) schedule()
    },
    stats() {
      return { active: active.size, retainedCount, retainedBytes, evictions, cancellations, failures, limitBytes }
    },
  }
}

export const coverQueue = createCoverQueue()
