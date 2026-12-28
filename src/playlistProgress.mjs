// One character per input row, at most 50,000. '+' is saved, '-' is an
// explicit exclusion and '?' is an unresolved match. No second track list,
// source text, URLs, filenames or provider IDs are stored in the marker.
const validKey = (key) => typeof key === 'string' && /^[a-f0-9]{64}$/.test(key)
function validSlots(slots, size) {
  if (typeof slots !== 'string' || slots.length > 50_000 || !/^[+?-]+$/.test(slots)) return false
  let count = 0
  for (const slot of slots) if (slot === '+') count++
  return count === size
}

async function digest(values) {
  const bytes = new TextEncoder().encode(JSON.stringify(values))
  const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes))
  return Array.from(hash, (byte) => byte.toString(16).padStart(2, '0')).join('')
}

// Called in the worker while sanitized references are still available.
// In particular, two different ID-only lists must not look identical.
export function playlistSource(rows, playlistIndex = 0) {
  const fields = rows.map(({ title, artist, album, duration, explicit, live, editionConflict, reference, position }) =>
    [title?.normalize(), artist?.normalize(), album?.normalize(), duration, explicit, live, editionConflict, reference, position])
  return digest([playlistIndex, fields])
}

export function sameRecording(track, other) {
  if (track?.file || other?.file) return !!track?.file && track.file === other?.file
  return track?.id != null && other?.id != null && String(track.id) === String(other.id)
}

export function sameTitle(a, b) {
  return typeof a?.title === 'string' && typeof b?.title === 'string' &&
    a.title.trim().normalize('NFC') === b.title.trim().normalize('NFC')
}

// Older imports have no source marker. Ask before copying a same-name
// subsequence. Only offer filling gaps if both ends agree, there is exactly
// one target, and matching from either end assigns every repeat to the same slot.
export function legacyTransfer(lists, candidate, slots) {
  const tracks = candidate.tracks
  const shorter = lists.filter(list => sameTitle(list, candidate) && Array.isArray(list.tracks) &&
    list.tracks.length >= 2 && list.tracks.length < tracks.length)
  // Avoid rescanning the entire input for every old playlist called e.g.
  // "New playlist". This filter only rejects impossible matches.
  const key = track => track?.file || String(track?.id)
  const available = shorter.length > 1 && new Set(tracks.map(key))
  let legacy
  for (const list of shorter) {
    if (available && list.tracks.some(track => !available.has(key(track)))) continue
    const positions = []
    for (let i = 0; i < tracks.length && positions.length < list.tracks.length; i++) {
      if (sameRecording(list.tracks[positions.length], tracks[i])) positions.push(i)
    }
    if (positions.length !== list.tracks.length) continue
    if (legacy || list.importProgress || !list.id || lists.some(other => other !== list && other.id === list.id) ||
        slots.length !== tracks.length ||
        positions[0] !== 0 || positions.at(-1) !== tracks.length - 1) return { possible: true }
    let j = positions.length - 1
    for (let i = tracks.length - 1; i >= 0 && j >= 0; i--) {
      if (!sameRecording(list.tracks[j], tracks[i])) continue
      if (positions[j] !== i) return { possible: true }
      j--
    }
    const previous = Array(tracks.length).fill('?')
    for (const index of positions) previous[index] = '+'
    legacy = { list, slots: previous.join(''), legacy: true }
  }
  if (legacy) return { possible: true, legacy }
}

function orderKey(source, slots, tracks) {
  return digest([source, slots, tracks.map(t => t.file ? ['file', t.file] : ['id', String(t.id)])])
}

export async function playlistProgress(lists, source, size) {
  if (!validKey(source)) return null
  const matches = lists.filter(list => list.importProgress?.source === source)
  if (!matches.length) return null
  const [list] = matches
  const { slots, order } = list.importProgress
  if (matches.length !== 1 || !list.id || lists.some(other => other !== list && other.id === list.id) ||
      typeof list.title !== 'string' || !list.title.trim() || !Array.isArray(list.tracks) ||
      list.tracks.some(track => !track?.file && track?.id == null) ||
      !validSlots(slots, list.tracks.length) || slots.length !== size ||
      !validKey(order) || order !== await orderKey(source, slots, list.tracks))
    return { list, conflict: true }
  return { list, slots }
}

// Both the UI and the session treat the previous selections as immutable.
// Even if the catalog has changed, only previously open positions can be filled.
export async function prepareTransfer(candidate, { source, slots, target, legacy }, lists) {
  if (!validKey(source) || !validSlots(slots, candidate.tracks.length)) return null
  const prior = legacy ? legacyTransfer(lists, candidate, slots)?.legacy
    : await playlistProgress(lists, source, slots.length)
  if (prior?.conflict || prior?.list !== target) return null
  if (!target && !slots.includes('?') && !slots.includes('-')) return candidate

  let list = candidate
  if (target) {
    let old = 0, next = 0
    const tracks = []
    for (let i = 0; i < slots.length; i++) {
      if (prior.slots[i] === '+') {
        const saved = target.tracks[old++]
        if (slots[i] !== '+' || !sameRecording(saved, candidate.tracks[next++])) return null
        tracks.push(saved)
      } else if (slots[i] === '+') tracks.push(candidate.tracks[next++])
    }
    if (tracks.length <= target.tracks.length) return null
    list = { ...target, tracks }
  }
  const order = await orderKey(source, slots, list.tracks)
  return { ...list, importProgress: { source, slots, order } }
}
