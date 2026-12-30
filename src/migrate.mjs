// Upgrade 0.1/0.2 profiles before the first render. Retain local audio attached to retired entries.
export function migrateLibrary(storage) {
  if (storage.getItem('service') === null) return
  const read = (key, fallback) => JSON.parse(storage.getItem(key)) ?? fallback
  const write = (key, value) => storage.setItem(key, JSON.stringify(value))
  const retired = (t) => t?.spotify || String(t?.id).startsWith('sp-')
  const cleanCover = (uri) =>
    /https?:\/\/([^/]+\.)?(scdn\.co|spotifycdn\.(com|net))\//i.test(uri) ? '' : uri
  const convert = (t) => {
    if (!retired(t)) return t
    if (!t.file) return null
    return {
      id: 'local-' + t.file,
      file: t.file,
      title: t.title,
      artist: t.artist,
      seconds: t.seconds,
      lyrics: t.lyrics,
      cover: cleanCover(t.cover),
      source: 'Файл',
      at: t.at,
    }
  }
  const tracks = (items) => items.map(convert).filter(Boolean)
  const list = (l) => {
    // Validate before the object spread can turn a corrupt scalar into an empty playlist.
    if (!l || typeof l !== 'object' || Array.isArray(l)) throw Error()
    return { ...l, cover: cleanCover(l.cover), tracks: tracks(l.tracks ?? []) }
  }
  try {
    const old = read('queue', []),
      pos = read('position', 0)
    const queue = tracks(old)
    const index = Math.max(0, Math.min(queue.length - 1, tracks(old.slice(0, pos)).length))
    const resume = read('resume', null)
    const selected = old[pos]
    // Keep progress only when this queue entry survives the conversion.
    // A removed item can share its resulting index with a different song.
    if (resume && retired(selected) && selected.file && resume.id === selected.id)
      write('resume', { ...resume, id: convert(selected).id })
    const settings = read('settings', {})
    delete settings.spotifySource
    const files = read('files', [])
    const edits = Object.values(read('edits', {}))
    for (const t of edits.filter(retired).map(convert).filter(Boolean)) {
      if (!files.some((x) => x.id === t.id)) files.push(t)
    }
    const entries = {
      queue,
      position: index,
      settings,
      files,
      history: tracks(read('history', [])),
      likes: tracks(read('likes', [])),
      lists: read('lists', []).map(list),
      edits: Object.fromEntries(edits.filter((t) => !retired(t)).map((t) => [t.id, t])),
      albumEdits: Object.fromEntries(
        Object.entries(read('albumEdits', {}))
          .filter(([, a]) => !retired(a))
          .map(([id, a]) => [id, list(a)]),
      ),
    }
    for (const [key, value] of Object.entries(entries)) write(key, value)
    storage.removeItem('service')
  } catch {
    return false
  }
  return true
}
