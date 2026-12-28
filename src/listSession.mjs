import { legacyTransfer, prepareTransfer, sameRecording, sameTitle } from './playlistProgress.mjs'

// Compare the actual ordered recording identifiers, never titles of individual
// tracks or sets of IDs. Repeated entries in a playlist are intentional.
function sameImport(a, b) {
  if (!sameTitle(a, b) ||
    !Array.isArray(a.tracks) || !Array.isArray(b.tracks) || a.tracks.length !== b.tracks.length) return false
  return a.tracks.every((track, i) => sameRecording(track, b.tracks[i]))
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
    // Playlist editors can rebuild the list object from its public fields.
    // Keep its marker by ID, even after a reorder, so the next attempt can
    // detect the edit instead of silently creating another playlist.
    const progress = new Map(current.filter(row => row.importProgress).map(row => [row.id, row.importProgress]))
    current = progress.size ? next.map(row =>
      progress.has(row.id) && !row.importProgress ? { ...row, importProgress: progress.get(row.id) } : row
    ) : next
    publish(current)
    if (importing) deferred = true
    else writer.put({ lists: current })
  }

  async function insert(list, checkExisting = false, { transfer, signal } = {}) {
    if (importing) throw Error('Сохранение…')
    importing = true
    try {
      await writer.flush()
      signal?.throwIfAborted()
      const target = transfer?.target
      if (transfer) {
        list = await prepareTransfer(list, transfer, current)
        signal?.throwIfAborted()
        if (!list) return { changed: true }
      }
      function conflict() {
        if (target && (!current.includes(target) || current.some(row => row !== target && row.id === target.id)))
          return { changed: true }
        if (transfer && current.some(row => row !== target && row.importProgress?.source === transfer.source))
          return { changed: true }
        if (!checkExisting || target) return
        if (current.some(row => sameImport(row, list))) return { duplicate: true }
        if (transfer) return legacyTransfer(current, list, transfer.slots)
      }
      const pending = conflict()
      if (pending) return pending
      const apply = () => target ? current.map(row => row === target ? list : row) : [list, ...current]
      const next = apply()
      await commit({ lists: next })
      // A sync response can arrive while the native transaction is in flight.
      const late = deferred && conflict()
      if (late) return late
      current = deferred ? apply() : next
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
      return inFlight.save.then(result => result?.changed || result?.possible ? result : { duplicate: true })
    if (importing) return Promise.reject(Error('Сохранение…'))
    const copy = options?.copy === true
    // A copy must not compete with the original for future retries. An
    // unrelated exact duplicate may predate the first partial transfer.
    const transfer = copy && options.transfer?.target ? undefined : options?.transfer
    const save = insert(list, !copy, { transfer, signal: options?.signal })
    inFlight = { list, save }
    return save.finally(() => {
      if (inFlight?.save === save) inFlight = null
    })
  }

  return { set, insert, importPlaylist }
}
