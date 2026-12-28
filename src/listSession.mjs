// Compare the actual ordered recording identifiers, never titles of individual
// tracks or sets of IDs. Repeated entries in a playlist are intentional.
function sameImport(a, b) {
  if (typeof a?.title !== 'string' || typeof b?.title !== 'string' ||
    a.title.trim().normalize('NFC') !== b.title.trim().normalize('NFC') ||
    !Array.isArray(a.tracks) || !Array.isArray(b.tracks) || a.tracks.length !== b.tracks.length) return false
  return a.tracks.every((track, i) => {
    const other = b.tracks[i]
    if (track?.file || other?.file) return !!track?.file && track.file === other?.file
    return track?.id != null && other?.id != null && String(track.id) === String(other.id)
  })
}

// Import success must mean SQLite has committed the new collection. Do not expose
// an optimistic list to cloud sync or leave it in the writer's retry buffer.
export function createListSession(initial, publish, writer, commit) {
  let current = initial
  let importing = false
  let inFlight = null
  let deferred = false

  function set(update) {
    const next = typeof update === 'function' ? update(current) : update
    if (current === next) return
    current = next
    publish(current)
    if (importing) deferred = true
    else writer.put({ lists: current })
  }

  async function insert(list, checkExisting = false) {
    if (importing) throw Error('Сохранение…')
    importing = true
    try {
      await writer.flush()
      if (checkExisting && current.some(row => sameImport(row, list))) return { duplicate: true }
      const next = [list, ...current]
      await commit({ lists: next })
      // A sync response can arrive while the native transaction is in flight.
      if (deferred && checkExisting && current.some(row => sameImport(row, list))) return { duplicate: true }
      current = deferred ? [list, ...current] : next
      publish(current)
      return list
    } finally {
      importing = false
      if (deferred) {
        deferred = false
        writer.put({ lists: current })
      }
    }
  }

  function importPlaylist(list, options) {
    // A second caller waits for the real result. Disk errors must reach both
    // callers and a second activation of "Create copy" cannot create two.
    if (inFlight && sameImport(inFlight.list, list))
      return inFlight.save.then(() => ({ duplicate: true }))
    if (importing) return Promise.reject(Error('Сохранение…'))
    const save = insert(list, options?.copy !== true)
    inFlight = { list, save }
    return save.finally(() => {
      if (inFlight?.save === save) inFlight = null
    })
  }

  return { set, insert, importPlaylist }
}
