import { createContext, useCallback, useEffect, useMemo, useReducer, useRef, useState } from 'react'
import { call } from './player'
import { storedValue, writer } from './storage.mjs'
import { lyricBytes, lyricDocument, lyricMoment, maxLyricBytes, trackChapters } from './lyricTiming.mjs'
import { lyricText as t } from './lyricText.mjs'
import { lyricCatalogId, lyricDefault } from './fileMatches.mjs'

export const LyricsContext = createContext(null)

const empty = Object.freeze({})

// Local file keys are opaque. Do not retain a path, stream URL, credentials,
// track title or listening history in the keys of the personal annotation maps.
function revision(value) {
  let a = 0x811c9dc5,
    b = 5381
  for (const char of String(value)) {
    const n = char.codePointAt(0)
    a = Math.imul(a ^ n, 16777619)
    b = Math.imul(b, 33) ^ n
  }
  return (a >>> 0).toString(36) + '-' + (b >>> 0).toString(36)
}

export function recordingKey(track) {
  if (!track?.id) return ''
  const source = track.file ? 'file' : track.audio ? 'original' : 'catalog'
  const version = track.file ? track.digest || track.file : String(track.audio || '').split(/[?#]/, 1)[0]
  return [source, revision(track.id), revision(version)].join(':')
}

function usePersonalRecord(field, key) {
  const [values, save] = useState(() => storedValue(field, {}))
  const latest = useRef(values)
  const record = key && values?.[key]
  const update = useCallback(
    (patch) => {
      if (!key) return
      const current = latest.current?.[key] || {}
      const changes = typeof patch === 'function' ? patch(current) : patch
      const next = { ...current, ...changes }
      for (const name of Object.keys(next)) if (next[name] == null) delete next[name]
      const entries = { ...latest.current }
      if (Object.keys(next).length) entries[key] = next
      else delete entries[key]
      // On profile change or close the writer is flushed directly after
      // checkpoint. A later React effect cannot participate in that flush.
      latest.current = entries
      writer.put({ [field]: entries })
      save(entries)
    },
    [key, save],
  )
  return [record && typeof record === 'object' ? record : empty, update]
}

function trimCache(requests) {
  let total = 0
  for (const [k, v] of [...requests].reverse()) {
    total += v.bytes || 0
    if (total > 4 * maxLyricBytes) requests.delete(k)
  }
  while (requests.size > 32) requests.delete(requests.keys().next().value)
}

// Mounted once per profile, before the startup snapshot is released. Only the
// existing catalog reader can request provider lyrics, and only while viewed.
export function useLyricLibrary(player, settings, notice, change) {
  const track = player.selected
  const key = recordingKey(track)
  const [record, edit] = usePersonalRecord('lyricEdits', key)
  const [timeline, annotate] = usePersonalRecord('trackNotes', key)
  const privateTrack = !!(settings.privateMode || player.privateTrack)
  const catalog = track?.file && (privateTrack || settings.autoFileMetadata === false) ? null : lyricCatalogId(track)
  const builtIn = lyricDefault(track, catalog)
  const sources = [builtIn]
  if (builtIn === 'original' || (builtIn === 'embedded' && catalog)) sources.push('catalog')
  if (record.imported?.text) sources.push('imported')
  if (record.personal?.text) sources.push('personal')
  const source = sources.includes(record.source) ? record.source : builtIn
  const shift = Number.isSafeInteger(record.offsets?.[source]) ? record.offsets[source] : 0
  const local = source === 'personal' || source === 'imported'
  const own = local ? record[source].text : source === 'embedded' ? track?.lyrics : null
  const text = typeof own === 'string' && !/^https?:\/\//i.test(own) ? own : ''
  // Provider results stay in memory, scoped to this mounted profile. Manual
  // timing and drafts are separate SQLite records and never enter this cache.
  const [requests] = useState(() => new Map())
  const [cacheVersion, invalidate] = useReducer((n) => n + 1, 0)
  const cacheKey = key + '/' + source + (source === 'catalog' && track?.file ? '/' + catalog : '')
  function cacheAction(action) {
    if (action === 'clear') requests.clear()
    else if (action === 'remove') requests.set(cacheKey, { removed: true })
    else requests.delete(cacheKey)
    trimCache(requests)
    invalidate()
  }
  const duration = player.duration || track?.seconds || 0
  const chapters = useMemo(
    () => trackChapters(track, timeline.chapters, duration),
    [
      key,
      track?.description,
      track?.comment,
      track?.chapters,
      track?.tags?.chapters,
      timeline.chapters,
      duration,
    ],
  )
  const notes = Array.isArray(timeline.notes) ? timeline.notes : []
  function jump(at) {
    if (!track || !Number.isFinite(at) || at < 0 || player.loading) return
    if (!player.active) return player.play([track], 0, false, false, { at })
    if (!player.duration && !player.playing)
      return player.play(player.queue, player.index, player.wave, false, { at })
    player.seek(at)
  }
  return {
    player,
    settings,
    change,
    notice,
    key,
    track,
    duration,
    record,
    edit,
    timeline,
    annotate,
    source,
    sources,
    local,
    privateTrack,
    text,
    shift,
    requests,
    catalog,
    chapters,
    notes,
    jump,
    cacheAction,
    cacheKey,
    cacheVersion,
  }
}

export function useLyricText(library, enabled = true) {
  const { key, source, text, catalog, requests, cacheKey, cacheVersion } = library
  const [loaded, setLoaded] = useState(null)
  const remote = enabled && key && (source === 'original' || source === 'catalog')
  useEffect(() => {
    if (!remote) {
      setLoaded(null)
      return
    }
    let current = true
    let entry = requests.get(cacheKey)
    if (entry?.removed) {
      setLoaded(null)
      return
    }
    if (!entry) {
      entry = {}
      requests.set(cacheKey, entry)
      trimCache(requests)
      entry.promise = call('lyrics', catalog, source === 'original')
        .then((value) => {
          if (requests.get(cacheKey) !== entry) return ''
          const bytes = lyricBytes(value)
          if (!bytes || bytes > maxLyricBytes) throw Error()
          entry.bytes = bytes
          trimCache(requests)
          return value
        })
        .catch(() => {
          if (requests.get(cacheKey) === entry) requests.delete(cacheKey)
          return ''
        })
    } else {
      requests.delete(cacheKey)
      requests.set(cacheKey, entry)
    }
    entry.promise.then((value) => {
      if (current) setLoaded({ cacheKey, cacheVersion, text: value })
    })
    return () => {
      current = false
    }
  }, [catalog, source, requests, remote, cacheKey, cacheVersion])
  if (!enabled) return ''
  if (!remote) return text
  if (requests.get(cacheKey)?.removed) return ''
  return loaded?.cacheKey === cacheKey && loaded.cacheVersion === cacheVersion
    ? loaded.text
    : null
}

export function useLyricDocument(library, enabled = true) {
  const text = useLyricText(library, enabled)
  const { shift, duration } = library
  const doc = useMemo(() => lyricDocument(text, { shift, duration }), [text, shift, duration])
  return { text, doc }
}

// Media events normally drive the render. Schedule only the next word or
// countdown boundary between events, without a permanent animation loop.
export function useLyricMoment(doc, player, overlay = false) {
  const [tick, redraw] = useReducer((n) => n + 1, 0)
  const live = !!doc.timed.length && player.playing && !player.loading
  const position = live ? player.playbackTime() : player.elapsed
  const moment = lyricMoment(doc, position)
  const { update } = moment
  useEffect(() => {
    if (!live || !Number.isFinite(update) || (!overlay && document.hidden)) return
    const delay = Math.max(12, Math.ceil((1000 * (update - position)) / (player.rate || 1)) + 1)
    const timer = setTimeout(redraw, delay)
    return () => clearTimeout(timer)
  }, [live, update, position, player.rate, tick, overlay])
  return moment
}

const envelope = '~ncl1~'
function captionText(moment, fallback, english) {
  const row = moment.row
  const word = row?.words?.[moment.word]
  const label = moment.count ? t('count', moment.count) : row?.text || fallback
  if ((word?.text && !moment.count) || english) {
    const start =
      word?.text && !moment.count ? row.words.slice(0, moment.word).reduce((n, v) => n + v.text.length, 0) : 0
    const width = word?.text && !moment.count ? word.text.length : 0
    const packet = envelope + JSON.stringify([label, start, width, english])
    if (packet.length <= 350) return packet
  }
  return label.startsWith(envelope) ? ' ' + label : label
}

export function useLyricOverlay(library, overlay) {
  const { player, record, settings, local, notice, source, privateTrack } = library
  const hidden = privateTrack || (local && record.showCaption !== source)
  const active = overlay && !!player.active && !hidden
  const { text, doc } = useLyricDocument(library, active)
  const moment = useLyricMoment(doc, player, true)
  const fallback = active ? player.active.title || 'noctlume' : 'noctlume'
  const value = overlay ? captionText(moment, fallback, settings.language === 'en') : ''
  const current = useRef(value)
  current.current = value
  useEffect(() => {
    if (overlay) call('caption', value).catch(() => {})
  }, [overlay, value])
  useEffect(() => {
    if (!overlay) return
    // A just-created caption WebView may still be mounting its IPC listener.
    const retry = setTimeout(() => call('caption', current.current).catch(() => {}), 950)
    return () => clearTimeout(retry)
  }, [overlay])
  useEffect(() => {
    if (active && text != null && !doc.timed.length) notice(t('noSynced'))
  }, [active, text, library.key])
}
