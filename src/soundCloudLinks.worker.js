import { readLinks } from './soundCloudLinks.mjs'
self.onmessage = ({ data }) => {
  try {
    self.postMessage({ result: readLinks(data.text, data.entries) })
  } catch (error) {
    self.postMessage({ error: error.message === 'limit' ? 'limit' : 'format' })
  }
}
