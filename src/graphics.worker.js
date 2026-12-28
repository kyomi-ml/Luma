import { createFrames } from './graphicsFrames'

// Each visible procedural canvas owns one worker. Only geometry, pointer
// coordinates and small frequency snapshots cross this boundary.
let frames
self.onmessage = ({ data }) => {
  if (data.canvas) {
    frames = createFrames(data.canvas, data.kind, (event) => self.postMessage(event))
  } else {
    frames.update(data)
  }
}
