// One-shot, hidden upgrade reader. No music service or player is loaded here.
// The parent supplies a single profile and current SQLite marker. It holds
// the database and validates each transfer independently.
import { readMaterial } from './backgroundMedia.mjs'
import { legacyState } from './storage.mjs'
import { encode, transferBackground } from './backgroundTransfer.mjs'

const send = (packet) => window.__TAURI__.core.invoke('material_packet', { packet })
async function copy() {
  const { owner, epoch, marker, library } = await send({ op: 'identity' })
  if (library) {
    window.__lumaTestLibrary?.()
    const { state, warning } = legacyState(localStorage)
    if (warning) state.migrationWarning = warning
    const data = new TextEncoder().encode(JSON.stringify(state))
    const part = 192 * 1024
    for (let offset = 0; offset < data.length; offset += part) {
      const end = Math.min(offset + part, data.length)
      const saved = await send({ op: 'snapshot', offset, data: encode(data.subarray(offset, end)) })
      if (saved !== end) return false
    }
    return true
  }
  await window.__lumaTestBackground?.(owner, marker)
  const material = await readMaterial(String(owner), marker)
  return transferBackground(
    { ...material, owner, epoch, marker },
    (_, value) => send(value),
    AbortSignal.timeout(90_000),
  )
}
copy()
  .catch(() => false)
  .then((ok) => send({ op: 'done', ok }))
  .catch(() => {})
