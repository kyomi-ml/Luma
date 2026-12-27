import assert from 'node:assert/strict'
import { filterTracks } from '../src/filterTracks.mjs'

const many = Array.from({ length: 200000 }, (_, i) => ({ title: 'Песня ' + i }))
const controller = new AbortController()
let yields = 0
const result = await filterTracks(many, '199999', (row) => row, {
  onYield: async () => yields++,
})
assert.deepEqual(result, [many[199999]])
assert(yields > 0, 'long scans yield to input')
const obsolete = await filterTracks(many, 'песня', (row) => row, {
  signal: controller.signal,
  onYield: async () => controller.abort(),
})
assert.equal(obsolete, null)
const a = { artist: 'Спектр' }
assert.deepEqual(await filterTracks([a,{},a], 'спектр', (row) => row), [a,a])
assert.deepEqual(await filterTracks([a], 'спектр', () => ({artist:'Другое'})), [])
console.log('PASS 200 000 rows, yielding, cancellation, repeated slots and resolved metadata')
