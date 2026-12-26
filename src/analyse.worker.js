import { analyse } from './analysis.mjs'
self.onmessage = ({ data }) => self.postMessage(analyse(data.samples, data.sr))
