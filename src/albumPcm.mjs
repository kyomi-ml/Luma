import { decodeWaveBlock, fetchSlice, waveFormat } from './waveMeasure.mjs'

// An optional source for an existing Web Audio slot. It owns neither a sink
// nor a queue. Only the player decides which track follows this one.
export class AlbumPcm extends EventTarget {
  constructor() {
    super()
    this.playbackRate = 1
    this.release()
  }
  emit(name) {
    this.dispatchEvent(new Event(name))
    this['on' + name]?.()
  }
  get currentTime() {
    return this.position() / (this.format?.rate || 1)
  }
  position() {
    if (this.origin == null) return this.offset
    const frame = Math.round(this.ctx.currentTime * this.format.rate) - this.origin
    return Math.max(this.offset, Math.min(this.frames, frame))
  }
  get endFrame() {
    return this.origin == null ? null : this.origin + this.frames
  }
  set currentTime(seconds) {
    if (!this.src || !Number.isFinite(seconds)) return
    const resume = !this.paused
    this.halt()
    this.offset = Math.max(0, Math.min(this.frames, Math.round(seconds * this.format.rate)))
    this.ended = false
    this.seeking = true
    this.emit('seeking')
    if (resume && this.offset < this.frames) {
      const run = this.begin()
      this.prime(run).catch(() => this.fail(run))
    } else {
      this.seeking = false
      this.emit('seeked')
      this.emit('timeupdate')
      if (resume) this.finish()
    }
  }
  halt() {
    clearInterval(this.timer)
    if (!this.run) return
    this.offset = this.position()
    this.origin = null
    this.run.controller.abort()
    for (const node of this.run.nodes) {
      node.onended = null
      node.stop()
      node.disconnect()
    }
    this.run.nodes.clear()
    this.run = null
    this.paused = true
    this.seeking = false
  }
  pause() {
    const playing = !this.paused
    this.halt()
    if (playing && !this.armed) this.emit('pause')
  }
  release() {
    this.halt()
    this.armed = this.ended = this.seeking = false
    this.paused = true
    this.readyState = this.offset = this.frames = 0
    this.src = ''
    this.origin = this.format = this.error = null
    this.duration = NaN
  }
  begin(signal) {
    const controller = new AbortController()
    const active = signal ? AbortSignal.any([controller.signal, signal]) : controller.signal
    const request = (url, options) => fetch(url, {
      ...options, signal: AbortSignal.any([active, options.signal, AbortSignal.timeout(3000)]),
    })
    this.run = { controller, active, nodes: new Set(), request }
    return this.run
  }
  async open(ctx, dry, url, { at = 0, startFrame = null, signal, margin = 1 } = {}) {
    this.release()
    if (!AbortSignal.any || ctx.sampleRate > 48000) return false
    this.armed = startFrame != null
    const run = this.begin(signal)
    try {
      const format = await waveFormat((from, size) => fetchSlice(url, from, size, run.request))
      run.active.throwIfAborted()
      if (!format || format.rate !== ctx.sampleRate || format.size < format.frame * format.rate / 2)
        throw Error('format')
      this.ctx = ctx
      this.dry = dry
      this.src = url
      this.format = format
      this.frames = format.size / format.frame
      this.duration = this.frames / format.rate
      this.offset = at > 0 && at < this.duration - margin ? Math.min(this.frames - 1, Math.round(at * format.rate)) : 0
      this.origin = startFrame
      await this.prime(run)
      return this.run === run ? true : null
    } catch {
      // The profile can stop the engine directly while the first read is
      // pending. Cancellation must never start the fallback element.
      if (this.run !== run) return null
      this.release()
      signal?.throwIfAborted()
      return false
    }
  }
  async play() {
    if (!this.paused) return
    if (this.offset >= this.frames) this.offset = 0
    await this.prime(this.begin())
  }
  async prime(run) {
    this.paused = this.ended = false
    run.offset = this.offset
    await this.block(run)
    run.active.throwIfAborted()
    this.readyState = 4
    if (!this.armed) this.activate()
  }
  activate() {
    this.armed = false
    if (this.seeking) {
      this.seeking = false
      this.emit('seeked')
    }
    this.emit('playing')
    if (!this.run) return
    // The timer is for UI and checkpoints. Only the context clock schedules PCM.
    this.timer = setInterval(() => this.emit('timeupdate'), 250)
    this.fill(this.run)
  }
  async fill(run) {
    if (run.reading) return
    run.reading = true
    try {
      // At most six seconds in the playing slot, two in the prepared slot.
      while (this.run === run && run.nodes.size < 3 && run.offset < this.frames) await this.block(run)
    } catch {
      this.fail(run)
    } finally {
      run.reading = false
    }
  }
  async block(run) {
    const { frame, start, channels, rate } = this.format
    const count = Math.min(this.frames - run.offset, 2 * rate)
    const bytes = await fetchSlice(this.src, start + run.offset * frame, count * frame, run.request)
    run.active.throwIfAborted()
    if (bytes.length !== count * frame) throw Error('truncated')
    const buffer = this.ctx.createBuffer(channels, count, rate)
    decodeWaveBlock(bytes, this.format, Array.from({ length: channels }, (_, i) => buffer.getChannelData(i)))
    const now = Math.round(this.ctx.currentTime * rate)
    this.origin ??= now + 1024 - this.offset
    const when = this.origin + run.offset
    if (when < now + 128) throw Error('late')
    const node = this.ctx.createBufferSource()
    node.buffer = buffer
    node.connect(this.dry)
    run.nodes.add(node)
    node.start(when / rate)
    run.offset += count
    node.onended = () => {
      node.disconnect()
      run.nodes.delete(node)
      if (run !== this.run) return
      if (!run.nodes.size) {
        if (run.offset === this.frames) this.finish()
        else this.fail(run)
      } else this.fill(run)
    }
  }
  fail(run) {
    if (this.run !== run) return
    this.halt()
    this.error = { code: 3 }
    if (!this.armed) this.emit('error')
  }
  finish() {
    this.halt()
    this.offset = this.frames
    this.ended = true
    if (this.armed) return
    this.emit('timeupdate')
    this.emit('pause')
    this.emit('ended')
  }
}
