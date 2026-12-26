const clamp = (n, limit) => Math.min(limit, Math.max(0, n))

// Snap the visible range to small blocks to avoid a React update on each scroll tick.
export function trackRange(count, top, height, pitch) {
  if (!count) return { start: 0, end: 0 }
  const block = 8
  const start = Math.floor(top / pitch / block) * block - block
  const end = Math.ceil((top + height) / pitch / block) * block + block
  return { start: clamp(start, count - 1), end: clamp(Math.max(1, end), count) }
}

export function trackSlot(items, { index, key }) {
  if (!items.length) return -1
  if (String(items[index]?.id) === key) return index
  const found = items.findIndex((t) => String(t.id) === key)
  return found < 0 ? clamp(index, items.length - 1) : found
}

export function keyboardSlot(key, index, length, height, pitch) {
  const jump = Math.max(1, Math.floor(height / pitch))
  const targets = {
    ArrowUp: index - 1,
    ArrowDown: index + 1,
    Home: 0,
    End: length - 1,
    PageDown: index + jump,
    PageUp: index - jump,
  }
  return Object.hasOwn(targets, key) ? clamp(targets[key], length - 1) : null
}
