import assert from 'node:assert/strict'
import { armDegrees } from '../src/turntable.mjs'
import { preferences } from '../src/preferences.mjs'

let last = -Infinity
for (let time = 0; time <= 360; time++) {
  const angle = armDegrees(time, 360) * Math.PI / 180
  assert(angle > last)
  const tipX = 430 + Math.cos(angle) * 196
  const tipY = 66 + Math.sin(angle) * 196
  const radius = Math.hypot(tipX - 205, tipY - 200)
  assert(Math.abs(radius - (167 - 92 * time / 360)) < 1e-6)
  last = angle
}
for (const value of [-1, 0, NaN, undefined, Infinity]) {
  assert.equal(armDegrees(10, value), armDegrees(0, 360))
  assert.equal(armDegrees(value, 30), armDegrees(0, 360))
}
assert.equal(armDegrees(400, 360), armDegrees(360, 360))
const eq = {bands: 6, gains: Array(12).fill(0)}
for (const stage of ['Обложка', 'Винил', 'Текст']) {
  assert.equal(preferences({stage},eq,0).settings.stage,stage)
}
for (const stage of ['Караоке', 'Спектр', 'invalid']) {
  assert.equal(preferences({ stage }, eq, 0).settings.stage, undefined)
}
for (const vinylFinish of ['black', 'graphite', 'silver']) {
  for (const vinylArtwork of [true, false]) {
    const settings = { stage: 'Винил', vinylFinish, vinylArtwork, silver: 'silver', artMotion: false }
    assert.deepEqual(preferences(settings, eq, 0).settings, settings)
  }
}
for (const invalid of ['constructor', 'blue', 1, null, ['silver'], {}]) {
  assert.deepEqual(preferences({ vinylFinish: invalid, vinylArtwork: invalid }, eq, 0).settings, {})
}
console.log('PASS turntable arm geometry, duration boundaries, and saved room modes')
