class Pitch extends AudioWorkletProcessor {
  constructor() {
    super()
    this.rings = [new Float32Array(16384), new Float32Array(16384)]
    this.head = 0
    this.phase = 0
    this.ratio = 1
    this.port.onmessage = (e) => (this.ratio = 2 ** (e.data / 12))
  }
  process(inputs, outputs) {
    const input = inputs[0],
      out = outputs[0]
    if (!input.length) return true
    const size = Math.min(12000, sampleRate * 0.085)
    for (let i = 0; i < out[0].length; i++) {
      const a = this.phase,
        b = (a + 0.5) % 1,
        w = 0.5 - 0.5 * Math.cos(a * 2 * Math.PI)
      for (let c = 0; c < out.length; c++) {
        const ring = this.rings[c],
          v = (input[c] || input[0])[i]
        ring[this.head] = v
        const x = this.head + 16382 - a * size,
          y = this.head + 16382 - b * size
        const ix = Math.floor(x),
          iy = Math.floor(y)
        out[c][i] =
          this.ratio === 1
            ? v
            : w * (ring[ix & 16383] * (1 - x + ix) + ring[(ix + 1) & 16383] * (x - ix)) +
              (1 - w) * (ring[iy & 16383] * (1 - y + iy) + ring[(iy + 1) & 16383] * (y - iy))
      }
      this.head = (this.head + 1) & 16383
      this.phase = (this.phase + (1 - this.ratio) / size + 1) % 1
    }
    return true
  }
}
registerProcessor('shift', Pitch)
