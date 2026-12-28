import { preferences } from './preferences.mjs'
import { uiLocale } from './uiText.mjs'

export const soundText = (ru, en) => (uiLocale() === 'en-US' ? en : ru)
export const profileLimit = 32
export const profileTitle = (name) =>
  typeof name === 'string' ? name.replace(/[\s\u0000-\u001f]+/g, ' ').trim().slice(0, 48) : ''

// A headphone correction belongs to an output. A preset should never switch
// the correction, the remembered volume or a track's recording source.
export function soundSnapshot(eq) {
  const clean = preferences({}, eq).eq
  delete clean.profile
  return { ...clean, gains: [...clean.gains] }
}

export function savedProfiles(data) {
  const valid = []
  if (!Array.isArray(data)) return valid
  for (const entry of data.slice(0, profileLimit * 2)) {
    const name = profileTitle(entry?.name)
    if (!name || typeof entry.id !== 'string' || !/^[a-zA-Z0-9_-]{1,64}$/.test(entry.id)) continue
    if (valid.some((p) => p.id === entry.id || p.name.toLowerCase() === name.toLowerCase())) continue
    try {
      valid.push({ id: entry.id, name, eq: soundSnapshot(entry.eq) })
    } catch {
      continue
    }
    if (valid.length === profileLimit) break
  }
  return valid
}
