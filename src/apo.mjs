import { filters, maxFilters } from './dsp.mjs'

export const maxApoBytes = 65536
const number = (text) => Number(text.replace(',', '.'))
const peak = /^filter(?:\s+\d+)?:\s*on\s+pk\s+fc\s+([+]?\d+(?:[.,]\d+)?)\s*hz\s+gain\s+([+-]?\d+(?:[.,]\d+)?)\s*db\s+q\s+([+]?\d+(?:[.,]\d+)?)$/i
const pre = /^preamp:\s*([+-]?\d+(?:[.,]\d+)?)\s*db$/i

// Interpret only the two supported declarations. Includes, commands, paths
// and per-channel directives never reach the host or get reproduced in logs.
export function parseApo(text) {
  if (typeof text !== 'string' || text.length > maxApoBytes || text.includes('\0')) throw Error('format')
  const lines = text.trimEnd().split(/\r\n?|\n/)
  if (lines.length > 256) throw Error('limit')
  let preamp = null
  let off = 0
  const unsupported = []
  const accepted = []
  for (let i = 0; i < lines.length; i++) {
    const line = i + 1
    const input = lines[i].split('#', 1)[0].trim()
    if (!input) continue
    if (/^filter(?:\s+\d+)?:\s*off\b/i.test(input)) {
      off++
      continue
    }
    const preampMatch = pre.exec(input)
    if (preampMatch && Math.abs(number(preampMatch[1])) <= 12 && preamp === null) {
      preamp = number(preampMatch[1])
      continue
    }
    const pk = peak.exec(input)
    if (pk) {
      const row = { hz: number(pk[1]), db: number(pk[2]), q: number(pk[3]) }
      if (filters([row]).length) {
        accepted.push({ line, ...row })
        continue
      }
    }
    const type = /^(?:filter(?:\s+\d+)?:\s*on\s+)?(pk|ls|hs|lp|hp|preamp|include|graphiceq|channel|device)\b/i.exec(input)
    unsupported.push({ line, type: type?.[1].toUpperCase() ?? '—' })
  }
  if (preamp === null && !accepted.length) throw Error('format')
  return { preamp, accepted, unsupported, off }
}

export function apoChange(preview, selected) {
  const change = {}
  const { preamp, accepted } = preview
  const rows = accepted.filter((row) => selected.includes(row.line))
  if (selected.length > maxFilters || rows.length !== selected.length) throw Error('selection')
  if (rows.length) {
    change.peq = filters(rows)
    change.peqBypass = false
  }
  if (preamp !== null) {
    change.preamp = preamp
    change.auto = false
  } else if (!rows.length) throw Error('selection')
  return change
}
