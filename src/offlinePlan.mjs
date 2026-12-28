export const quotaChoices = [0, 512, 1024, 5120, 10240, 20480, 51200, 102400]
export function quotaMiB(settings) {
  return quotaChoices.includes(settings?.personalQuotaMiB) ? settings.personalQuotaMiB : 0
}

const digest = /^[a-f0-9]{64}$/
const maxSize = 1024 ** 3

export function followedLists(settings) {
  const primary = settings.personalList
  if (typeof primary !== 'string' || !primary) return []
  const extra = Array.isArray(settings.personalLists) ? settings.personalLists : []
  return [...new Set([primary, ...extra.filter((id) => typeof id === 'string' && id)])]
}

// Only file IDs inside both a selected list and the owner's freshly fetched
// inventory qualify. Catalog IDs and links are never download requests.
export function offlineSelection(follow, lists, files) {
  const byId = new Map(lists.map((l) => [l.id, l]))
  const stored = new Map(
    files
      .filter(
        (t) =>
          !t.localOnly && digest.test(t.id) && Number.isSafeInteger(t.size) && t.size > 0 && t.size <= maxSize,
      )
      .map((t) => [t.id, t]),
  )
  const tracks = new Map()
  let removed = 0,
    skipped = 0
  for (const id of new Set(follow)) {
    const list = byId.get(id)
    if (!list) {
      removed++
      continue
    }
    for (const row of list.tracks) {
      if (stored.has(row.fileId)) tracks.set(row.fileId, stored.get(row.fileId))
      else skipped++
    }
  }
  return { rows: [...tracks.values()], removed, skipped }
}

export function uploadPlan(files, sizes, remote, automatic = false) {
  const owned = new Map(sizes.map((item) => [item.key, item]))
  const known = new Set(remote.filter((t) => !t.localOnly).map((t) => t.id))
  const seen = new Set()
  const pending = []
  const excluded = {}
  let bytes = 0
  const skip = (reason) => {
    excluded[reason] = (excluded[reason] || 0) + 1
  }
  for (const track of files) {
    const key = track.file
    const record = owned.get(key)
    if (!record) {
      skip('owner')
      continue
    }
    if (known.has(track.digest)) {
      skip('already')
      continue
    }
    if (seen.has(key)) {
      skip('duplicate')
      continue
    }
    if (record.issue || !Number.isSafeInteger(record.size) || record.size <= 0 || record.size > maxSize) {
      skip(record.issue === 'missing' ? 'missing' : 'format')
      continue
    }
    if (!digest.test(track.digest) && (automatic || track.digest)) {
      skip('reindex')
      continue
    }
    if (track.digest) known.add(track.digest)
    seen.add(key)
    bytes += record.size
    pending.push({
      key,
      expectedSize: record.size,
      modified: record.modified,
      digest: track.digest,
      title: track.title,
      artist: track.artist,
      seconds: track.seconds,
    })
  }
  return { pending, bytes, excluded, issues: [] }
}

// A preview only approves the selected revisions. A later scan can remove
// those rows, but it must never add new recordings to an approved batch.
// Build one index lazily for both the running batch and its visible preview.
export function reviewUploads(files) {
  let live
  return (plan, completed) => {
    if (!plan?.pending.length) return plan
    if (!live) {
      live = new Map()
      for (const track of files) if (track?.file) live.set(track.file, track)
    }
    const pending = plan.pending.filter((item) => {
      if (completed?.has(item.key)) return true
      const current = live.get(item.key)
      return (
        current &&
        (current.digest || '') === (item.digest || '') &&
        current.title === item.title &&
        current.artist === item.artist &&
        current.seconds === item.seconds
      )
    })
    const removed = plan.pending.length - pending.length
    if (!removed) return plan
    const issues = new Set(plan.issues)
    return {
      ...plan,
      pending,
      bytes: pending.reduce((total, item) => total + item.expectedSize, 0),
      excluded: { ...plan.excluded, changedFile: (plan.excluded.changedFile || 0) + removed },
      issues: pending.filter((item) => issues.has(item.key)).map((item) => item.key),
    }
  }
}

export function offlineInventory(files, lists) {
  const local = new Map(),
    personal = new Map()
  const add = (track) => {
    const key = track?.file
    if (typeof key !== 'string' || !key) return
    if (key.startsWith('cloud-')) {
      const id = key.slice(6)
      if (digest.test(id) && !personal.has(id)) personal.set(id, track)
    } else if (!local.has(key)) local.set(key, track)
  }
  files.forEach(add)
  for (const list of lists) list.tracks?.forEach(add)
  return { local, personal }
}

export function offlineIssues(inventory, missing, remote, downloaded) {
  const unavailable = new Set(missing)
  const present = new Set()
  const groups = { missing: [], moved: [], pending: [], detached: [] }
  for (const [key, row] of inventory.local) {
    if (!unavailable.has(key) && digest.test(row.digest)) present.add(row.digest)
  }
  for (const key of unavailable) {
    const row = inventory.local.get(key)
    if (row) groups[present.has(row.digest) ? 'moved' : 'missing'].push(row)
  }
  const disk = new Set(downloaded)
  const cloud = new Map(remote.filter((t) => !t.localOnly && digest.test(t.id)).map((t) => [t.id, t]))
  for (const [id, t] of cloud) if (!disk.has(id)) groups.pending.push(t)
  for (const [id, t] of inventory.personal) if (!cloud.has(id) && !disk.has(id)) groups.detached.push(t)
  return groups
}
