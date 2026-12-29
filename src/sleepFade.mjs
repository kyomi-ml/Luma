export function sleepWindow(deadline, now, seconds = 5) {
  if (!Number.isFinite(deadline) || !Number.isFinite(seconds) || seconds <= 0) return null
  const remaining = Math.max(0, (deadline - now) / 1000)
  const fade = Math.min(remaining, 12, seconds)
  return { delay: remaining - fade, seconds: fade }
}

// Use the audio clock so rendering and background timer throttling do not
// affect the fade. Master gain and per-track normalisation stay untouched.
export function scheduleSleep(gain, time, window) {
  gain.cancelAndHoldAtTime(time)
  if (!window) {
    gain.linearRampToValueAtTime(1, time + 0.15)
    return
  }
  if (window.delay > 0) {
    if (gain.value < 1) gain.linearRampToValueAtTime(1, time + Math.min(window.delay, 0.15))
    gain.setValueAtTime(1, time + window.delay)
  }
  gain.linearRampToValueAtTime(0, time + window.delay + Math.max(0.005, window.seconds))
}
