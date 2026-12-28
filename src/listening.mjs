// Measure active wall time. Neither seeking nor changing speed adds media time to this counter.
export function createListening(write, clock = () => performance.now()) {
  let event, interval
  function save() {
    if (!interval) return
    const { id, start, at } = interval
    write({ listening: { [id]: { ...event, at, played: Math.max(0, Math.round(clock() - start)) } } })
  }
  function pause() {
    save()
    interval = undefined
  }
  function resume() {
    if (!event || interval) return
    interval = { id: crypto.randomUUID(), start: clock(), at: Date.now() }
    save()
  }
  function end() {
    pause()
    event = undefined
  }
  function begin(track, source) {
    end()
    event = { id: crypto.randomUUID(), track: String(track), source, started: Date.now() }
    resume()
  }
  function clear() {
    event = interval = undefined
    write({ clearListening: true })
  }
  return { begin, save, pause, resume, end, clear, currentId: () => event?.id }
}
