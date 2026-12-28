import { useEffect, useRef } from 'react'
import { call } from './player'
import { writer } from './storage.mjs'
import { matchFiles } from './fileMatches.mjs'
import { searchCatalog } from './playlistTransferModel.mjs'

// The library is shared between Windows profiles. Only consider recordings
// owned by this Yandex profile. The 'owned' operation uses the local SQLite
// ownership index, independent of the cloud connection and upload settings.
export function useFileMatches({ uid, files, selected, matches, save, favorites, chart }) {
  const cache = useRef(matches)
  cache.current = matches
  useEffect(() => {
    if (!uid || !files.length) return
    const controller = new AbortController()
    const { signal } = controller
    async function run() {
      await writer.flush()
      signal.throwIfAborted()
      const keys = await call('cloud', { op: 'owned' })
      if (signal.aborted || !Array.isArray(keys) || !keys.length) return
      await matchFiles({
        files,
        selected,
        known: [favorites, chart],
        previous: cache.current,
        owned: new Set(keys),
        signal,
        search: (query) => searchCatalog(call, query, signal),
        publish: (entries) => save({ uid, entries }),
      })
    }
    // Let file imports and rapid queue changes settle before doing any work.
    const timer = setTimeout(() => run().catch(() => {}), 700)
    return () => {
      clearTimeout(timer)
      controller.abort()
    }
  }, [uid, files, selected, save, favorites, chart])
}
