import { parsePlaylist, MAX_BYTES } from './playlistImport.mjs'
import { importQuery } from './playlistMatch.mjs'
import { portableDocument, publicPlaylist } from './playlistDocuments.mjs'
import { playlistSource } from './playlistProgress.mjs'

// Do not copy raw file paths, service IDs or links back into the UI.
self.onmessage = async ({ data: { source, playlistIndex, format, linked } }) => {
  try {
    if (format) return self.postMessage({ result: portableDocument(source, format) })
    if (source.size > MAX_BYTES || source.length > MAX_BYTES)
      return self.postMessage({ error: 'IMPORT_TOO_LARGE' })
    const pasted = typeof source === 'string'
    const result = linked
      ? publicPlaylist(source)
      : parsePlaylist(
          pasted ? source : await source.arrayBuffer(),
          pasted ? 'playlist.txt' : source.name,
          playlistIndex,
        )
    result.sourceKey = await playlistSource(result.rows, playlistIndex)
    result.rows = result.rows.map((row) => {
      const { title, artist, album, duration, position, explicit, live, editionConflict } = row
      return { title, artist, album, duration, position, explicit, live, editionConflict, query: importQuery(row) }
    })
    self.postMessage({ result })
  } catch (error) {
    self.postMessage({ error: error.code || 'IMPORT_INVALID' })
  }
}
