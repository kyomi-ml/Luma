class Output extends AudioWorkletProcessor {
  constructor() {
    super()
    this.samples = new Float32Array(2048)
    this.i = 0
  }
  process([input]) {
    if (input?.[0])
      for (let n = 0; n < input[0].length; n++) {
        this.samples[this.i++] = input[0][n]
        this.samples[this.i++] = (input[1] || input[0])[n]
        if (this.i === 2048) {
          this.port.postMessage(this.samples)
          this.i = 0
        }
      }
    return true
  }
}
registerProcessor('exclusive', Output)
