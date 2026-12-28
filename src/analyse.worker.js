import { audioMeter } from './audioMeasure.mjs'
import { analyseWave, fetchSlice } from './waveMeasure.mjs'

self.onmessage = async ({ data }) => {
  try {
    if (data.wave) {
      const result = await analyseWave(
        (from, size) => fetchSlice(data.wave, from, size),
        (progress) => self.postMessage({ progress }),
      )
      self.postMessage({ result })
      return
    }
    const meter = audioMeter(data.rate, data.channels.length)
    meter.push(data.channels)
    self.postMessage({ result: meter.finish() })
  } catch {
    self.postMessage({ failed: true })
  }
}
