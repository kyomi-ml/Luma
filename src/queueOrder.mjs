// Queue positions identify *occurrences*. Two consecutive copies may even
// point to the same JS object. Never attach navigation state to the recording.
const historyLimit = 1024
const seed = () => Math.floor(Math.random() * 0xffffffff) || 1
const valid = (n) => Number.isInteger(n) && n >= 0 && n <= 0xffffffff
const mask = (n) => new Uint32Array(Math.ceil(n / 32))
const has = (bits, i) => !!(bits[i >>> 5] & (1 << (i & 31)))
const mark = (bits, i) => (bits[i >>> 5] |= 1 << (i & 31))
const unmark = (bits, i) => (bits[i >>> 5] &= ~(1 << (i & 31)))

// Persist the seed, not a second copy of the shuffled queue. A scan cursor
// skips played positions at most once per cycle, including on manual jumps.
function permutation(length, state) {
  const rows = new Uint32Array(length)
  for (let i = 0; i < length; i++) {
    state ^= state << 13
    state ^= state >>> 17
    state ^= state << 5
    const target = (state >>> 0) % (i + 1)
    rows[i] = rows[target]
    rows[target] = i
  }
  return rows
}

// Detect an old order after a restore/import. Local IDs and file keys never
// leave the profile. Cloud snapshots retain the precise slot in the raw array.
function signature(rows) {
  let value = 0
  for (const t of rows) {
    const text = String(t?.id) + '|' + (t?.file || '') + '|'
    for (let i = 0; i < text.length; i++) value = (Math.imul(value, 31) + text.charCodeAt(i)) | 0
  }
  return value
}

// Most orders are consecutive ranges. A one-row drag should not write
// 100 000 IDs again at every checkpoint.
function ranges(ids) {
  const runs = []
  for (let i = 0; i < ids.length;) {
    const start = i++
    while (i < ids.length && ids[i] === ids[i - 1] + 1) i++
    runs.push(ids[start], i - start)
  }
  return runs
}

function restoreIds(order, saved) {
  const n = order.rows.length
  if (
    !valid(saved.nextId) ||
    saved.nextId < n ||
    saved.nextId > 0xffffffff - n ||
    !Array.isArray(saved.ids) ||
    saved.ids.length > 2 * n
  )
    return false
  const ids = new Uint32Array(n)
  let filled = 0
  for (let i = 0; i < saved.ids.length; i += 2) {
    const start = saved.ids[i],
      size = saved.ids[i + 1]
    if (!valid(start) || !valid(size) || !size || start + size > saved.nextId || size > n - filled)
      return false
    for (let j = 0; j < size; j++) ids[filled++] = start + j
  }
  if (filled !== n || (saved.ids.length > 2 && new Set(ids).size !== n)) return false
  order.nextId = saved.nextId
  order.ids = ids
  order.runs = saved.ids
  return true
}

function push(history, slot) {
  if (history.length >= historyLimit) history.shift()
  history.push(slot)
}

// For re-planning a timed mix or applying an external sort. Explicit drag
// actions supply their own mapping, because they may clone the moved object.
function priorSlots(before, oldSlot, rows, slot) {
  const heads = new Map(),
    older = new Int32Array(before.length)
  for (let i = before.length - 1; i >= 0; i--) {
    if (i === oldSlot && rows[slot] === before[i]) continue
    older[i] = heads.get(before[i]) ?? -1
    heads.set(before[i], i)
  }
  return (i) => {
    if (i === slot && rows[i] === before[oldSlot]) return oldSlot
    const source = heads.get(rows[i]) ?? -1
    if (source >= 0) heads.set(rows[i], older[source])
    return source
  }
}

export class QueueOrder {
  constructor(rows, slot, shuffle, saved) {
    const n = rows.length
    this.rows = rows
    this.slot = slot
    this.shuffle = !!shuffle
    this.revision = 0
    this.nextId = n
    this.seed = seed()
    this.heard = true
    this.past = []
    this.forward = []
    this.seen = mask(n)
    this.priority = mask(n)
    this.cursor = 0
    this.nextManual = 0
    this.ids = new Uint32Array(n)
    this.stamp = signature(rows)
    const slots = (a) => Array.isArray(a) && a.length <= historyLimit && a.every((i) => valid(i) && i < n)
    const bits = (a) => Array.isArray(a) && a.length === this.seen.length && a.every(valid)
    if (
      saved?.v === 1 &&
      saved.length === n &&
      saved.stamp === this.stamp &&
      saved.slot === slot &&
      saved.shuffle === this.shuffle &&
      valid(saved.seed) &&
      saved.seed &&
      slots(saved.past) &&
      slots(saved.forward) &&
      bits(saved.seen) &&
      bits(saved.priority) &&
      restoreIds(this, saved)
    ) {
      this.past = saved.past.slice()
      this.forward = saved.forward.slice()
      this.seed = saved.seed
      this.heard = saved.heard !== false
      this.seen.set(saved.seen)
      this.priority.set(saved.priority)
      this.wave = saved.wave === true
    } else {
      for (let i = 0; i < n; i++) this.ids[i] = i
      this.runs = n ? [0, n] : []
    }
    if (n) {
      mark(this.seen, slot)
      unmark(this.priority, slot)
    }
  }

  snapshot(wave) {
    return {
      v: 1,
      stamp: this.stamp,
      length: this.rows.length,
      slot: this.slot,
      ids: this.runs,
      nextId: this.nextId,
      shuffle: this.shuffle,
      seed: this.seed,
      wave: !!wave,
      seen: Array.from(this.seen),
      priority: Array.from(this.priority),
      past: this.past.slice(),
      forward: this.forward.slice(),
      heard: this.heard,
    }
  }

  setShuffle(enabled) {
    if (this.shuffle === !!enabled) return
    this.shuffle = !!enabled
    this.past = []
    this.forward = []
    this.seen.fill(0)
    if (this.rows.length) mark(this.seen, this.slot)
    this.seed = seed()
    this.bag = this.rollover = null
    this.cursor = 0
    this.revision++
  }

  prioritize(index, enabled = true) {
    if (!this.rows[index] || index === this.slot) return
    if (enabled) {
      mark(this.priority, index)
      this.forward.length = 0
    } else unmark(this.priority, index)
    this.nextManual = Math.min(this.nextManual, index)
    this.revision++
  }

  previous() {
    if (!this.rows.length) return -1
    if (this.shuffle) return this.past.at(-1) ?? -1
    return this.slot ? this.slot - 1 : this.rows.length - 1
  }

  next(repeat = 0, automatic = false, eligible) {
    const n = this.rows.length
    if (!n) return -1
    while (this.nextManual < n && !has(this.priority, this.nextManual)) this.nextManual++
    if (this.forward.length) return this.forward.at(-1)
    if (this.nextManual < n) return this.nextManual
    if (repeat === 2 && automatic) return this.slot
    const allow = (i) => !eligible || this.rows[i].queuedByHand || eligible(this.rows[i])
    if (!this.shuffle) {
      for (let i = this.slot + 1; i < n; i++) if (allow(i)) return i
      if (repeat === 1) for (let i = 0; i <= this.slot; i++) if (allow(i)) return i
      return -1
    }
    this.bag ??= permutation(n, this.seed)
    while (this.cursor < n && has(this.seen, this.bag[this.cursor])) this.cursor++
    for (let i = this.cursor; i < n; i++) {
      const position = this.bag[i]
      if (!has(this.seen, position) && allow(position)) return position
    }
    if (repeat !== 1) return -1
    // Previewing the next round must not mutate the current round.
    const nextSeed = (this.seed + 0x9e3779b9) >>> 0 || 1
    this.rollover ??= { seed: nextSeed, bag: permutation(n, nextSeed) }
    this.rollover.slot = this.rollover.bag.findIndex((i) => (i !== this.slot || n === 1) && allow(i))
    return this.rollover.bag[this.rollover.slot] ?? -1
  }

  select(index, direction = 'jump', pending = false) {
    if (!this.rows[index]) return
    if (direction === 'next' && this.rollover && this.rollover.bag[this.rollover.slot] === index) {
      this.seed = this.rollover.seed
      this.bag = this.rollover.bag
      this.cursor = 0
      this.seen.fill(0)
    }
    this.rollover = null
    if (this.shuffle && this.slot !== index) {
      if (direction === 'back' && this.past.at(-1) === index) {
        this.past.pop()
        if (this.heard) push(this.forward, this.slot)
      } else {
        if (this.heard) push(this.past, this.slot)
        if (direction === 'next' && this.forward.at(-1) === index) this.forward.pop()
        else this.forward.length = 0
      }
    }
    // Reserve the slot immediately, so that another Next cannot choose it
    // again. Only successfully started audio goes in the navigation history.
    this.heard = !pending || (this.heard && this.slot === index)
    this.slot = index
    mark(this.seen, index)
    unmark(this.priority, index)
    this.revision++
  }

  // Carry the current occurrence, played set, manual priorities and both
  // directions of history through removal, insertion, a drag or a sort.
  rebase(rows, slot, source = priorSlots(this.rows, this.slot, rows, slot)) {
    const next = new QueueOrder(rows, slot, this.shuffle)
    next.nextId = this.nextId
    next.seed = this.seed
    const moved = new Int32Array(this.rows.length).fill(-1)
    for (let i = 0; i < rows.length; i++) {
      const old = source(i)
      if (old < 0 || !this.rows[old] || moved[old] !== -1) next.ids[i] = next.nextId++
      else {
        moved[old] = i
        next.ids[i] = this.ids[old]
        if (has(this.seen, old)) mark(next.seen, i)
        if (has(this.priority, old) && i !== slot) mark(next.priority, i)
      }
    }
    const update = (path) => path.map((i) => moved[i]).filter((i) => i >= 0)
    next.past = update(this.past)
    next.forward = update(this.forward)
    next.heard = this.heard && moved[this.slot] === slot
    next.runs = ranges(next.ids)
    return next
  }

  clear(automaticOnly = false) {
    const kept = []
    const back = new Set(this.past)
    const forward = new Set(this.forward)
    this.rows.forEach((t, i) => {
      const past = this.shuffle ? back.has(i) || (has(this.seen, i) && !forward.has(i)) : i < this.slot
      if (i === this.slot || past || (automaticOnly && (!t.suggestion || t.queuedByHand))) kept.push(i)
    })
    if (kept.length === this.rows.length) return this
    return this.rebase(
      kept.map((i) => this.rows[i]),
      kept.indexOf(this.slot),
      (i) => kept[i],
    )
  }
}
