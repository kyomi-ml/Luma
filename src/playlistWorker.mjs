// Send only descriptive fields. The host's track objects may contain local file
// keys, covers, provider identifiers and unrelated data that must not be exported.
export function documentSource(list) {
  if (!Array.isArray(list?.tracks)) throw 'IMPORT_INVALID'
  if (list.tracks.length > 50_000) throw 'IMPORT_TOO_MANY_ROWS'
  return {
    title: list.title === list.id ? '' : list.title,
    count: list.count,
    tracks: list.tracks.map((track) => {
      if (!track) return null
      const value = (field) =>
        typeof field === 'string' &&
        field.length <= 512 &&
        field !== track.file &&
        field !== track.id &&
        field !== track.cover
          ? field
          : ''
      return {
        title: value(track.title),
        artist: value(track.artist),
        album: value(track.album),
        version: value(track.version),
        seconds: track.seconds,
        ...(typeof track.explicit === 'boolean' && { explicit: track.explicit }),
        ...(typeof track.live === 'boolean' && { live: track.live }),
      }
    }),
  }
}

export function transferJob(data, signal) {
  return new Promise((resolve, reject) => {
    signal.throwIfAborted()
    const worker = new Worker(new URL('./playlistTransfer.worker.js', import.meta.url), { type: 'module' })
    let finished = false
    function finish(error, result) {
      if (finished) return
      finished = true
      worker.onmessage = worker.onerror = worker.onmessageerror = null
      worker.terminate()
      signal.removeEventListener('abort', abort)
      if (error) reject(error)
      else resolve(result)
    }
    const abort = () => finish(signal.reason)
    signal.addEventListener('abort', abort, { once: true })
    worker.onmessage = ({ data }) => finish(data.error, data.result)
    worker.onerror = worker.onmessageerror = () => finish('IMPORT_INVALID')
    try {
      worker.postMessage(data)
    } catch (error) {
      finish(error)
    }
  })
}
