const clampMs = (ms) => Math.round(Math.max(0, ms) * 10) / 10

export function startupSummary(value) {
  const clean = {}
  for (const key of ['profile', 'library', 'storage', 'interactive', 'firstFrame']) {
    const n = value?.[key]
    if (!Number.isFinite(n) || n < 0 || n >= 86400000) return null
    clean[key] = clampMs(n)
  }
  return clean
}

export function startupClock(now = () => performance.now()) {
  let profile, library, ready, input, paint, origin = 0
  return {
    begin() {
      if (profile !== undefined) origin = now()
      profile = now()
      library = ready = input = paint = undefined
    },
    profileReady() { library = now() },
    opened() { ready = now() },
    interactive() { input ??= now() },
    painted() { paint ??= now() },
    snapshot() {
      return startupSummary({
        profile: library - profile, library: ready - library, storage: ready - profile,
        interactive: input - origin, firstFrame: paint - origin,
      })
    },
  }
}

export const startup = startupClock()

export function resourceReason(settings, hint, preview = false) {
  if (settings.eco === true) return 'manual'
  if (settings.fullscreenSaver === true && hint?.fullscreen === true) return 'fullscreen'
  if (settings.batterySaver === true && hint?.battery === true) return 'battery'
  return preview ? 'preview' : ''
}

export function memorySummary(value) {
  function bytes(n) {
    return Number.isSafeInteger(n) && n >= 0 ? n : null
  }
  return {
    browserBytes: bytes(value?.browserBytes),
    rendererBytes: bytes(value?.rendererBytes),
    gpuProcessBytes: bytes(value?.gpuProcessBytes),
  }
}

function readings() {
  // 60 s × 300 Hz fits, even when a test runs on a high-refresh display.
  const values = new Float64Array(20000)
  let count = 0
  return {
    push(value) { values[count++ % values.length] = value },
    summary() {
      const sample = values.slice(0, count).sort()
      const at = (p) => sample.length ? clampMs(sample[Math.ceil(sample.length * p) - 1]) : null
      return { count: sample.length, p50: at(0.5), p95: at(0.95), p99: at(0.99), max: at(1) }
    },
  }
}

const actions = new Set(['navigation', 'window', 'menu', 'scroll', 'keyboard', 'seek', 'other'])
export function createTimeline() {
  const frames = readings()
  const delays = readings()
  const worstMs = {}
  let prev, recent = 'other', until = -1
  function action(kind, time) {
    recent = actions.has(kind) ? kind : 'other'
    until = time + 1000
  }
  return {
    action,
    input(kind, timestamp, now) {
      const ms = now - timestamp
      if (!Number.isFinite(ms) || ms < 0 || ms > 60000) return
      delays.push(ms)
      action(kind, now)
    },
    suspend() { prev = undefined; until = -1 },
    frame(now) {
      if (!Number.isFinite(now)) return
      if (now > prev) {
        const ms = now - prev
        frames.push(ms)
        const kind = prev < until ? recent : 'other'
        if (!worstMs[kind] || ms > worstMs[kind]) worstMs[kind] = clampMs(ms)
      }
      prev = now
    },
    snapshot() {
      return { framesMs: frames.summary(), inputMs: delays.summary(), worstMs: { ...worstMs } }
    },
  }
}
