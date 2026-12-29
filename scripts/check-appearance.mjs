import assert from 'node:assert/strict'
import {
  appearance,
  appearanceAttributes,
  homePreset,
  importTheme,
  materialTone,
  releaseDue,
  themeList,
  themeOf,
} from '../src/appearance.mjs'
import { inspectMedia, materialCaption, materialStore } from '../src/backgroundMedia.mjs'
import { transferBackground } from '../src/backgroundTransfer.mjs'
import { defaultLayout } from '../src/homeLayout.mjs'

const initial = appearance()
assert.equal(initial.glass, 100)
assert.equal(initial.uiScale, 100)
assert.equal(initial.silver, 'graphite')
assert.deepEqual(
  appearance({ silver: 'pink', uiScale: 900, density: 'unknown', grain: 200, glass: -1 }),
  initial,
)
const preset = homePreset(defaultLayout, 'library')
assert.deepEqual(preset.order.slice(0, 3), ['resume', 'files', 'lists'])
const expected = themeOf({ silver: 'black', glass: 17, density: 'compact', uiScale: 150 }, preset)
const file = themeOf(
  {
    ...expected.look,
    source: 'C:/private',
    secret: 'token',
    materialId: 'private-marker',
    name: 'Private profile',
  },
  { ...preset, secret: 'private' },
)
assert.deepEqual(file, expected)
assert.deepEqual(importTheme(JSON.parse(JSON.stringify(file))), expected)
assert(!JSON.stringify(file).includes('private'))
for (const value of [
  null,
  {},
  { ...file, type: 'other' },
  { ...file, version: 2 },
  { ...file, material: 'blob:' },
  { ...file, look: { ...file.look, external: 'sample' } },
  { ...file, look: { ...file.look, glass: 101 } },
  { ...file, look: { ...file.look, uiScale: 155 } },
  { ...file, home: { ...preset, hidden: ['files', 'files'] } },
  { ...file, home: { ...preset, order: ['nonexistent'] } },
])
  assert.throws(() => importTheme(value))
const saved = themeList([
  { name: 'A', theme: file },
  { name: 'A', theme: file },
  null,
  { name: 'B', theme: {} },
])
assert.deepEqual(saved, [{ name: 'A', theme: expected }])
const size = (density, uiScale) =>
  parseFloat(appearanceAttributes({ density, uiScale }).style['--ui-track-height'])
assert(size('compact', 100) < size('regular', 100))
assert(size('regular', 100) < size('relaxed', 100))
assert(size('compact', 150) > size('regular', 100))
assert.equal(appearanceAttributes(initial).style['--silver-light'], 0.66)
assert.equal(appearanceAttributes(initial).style['--pane-strength'], '100%')
for (const glass of [0, 40, 100])
  for (const frost of [0, 50, 100])
    assert.equal(appearanceAttributes({ glass, frost }).style['--pane-strength'], glass + '%')
assert.equal(releaseDue('a', 'b', true), false)
assert.equal(releaseDue('a', 'b', false), true)
assert.equal(releaseDue('b', 'b', false), false)
console.log(
  'PASS existing defaults, home presets, JSON roundtrip, metadata isolation, density and release notice',
)

for (const matte of [0, 30, 50, 80, 100]) {
  for (let value = 0; value < 256; value++) {
    const pixels = [value, value, value, 255]
    const tone = materialTone(pixels, matte)
    assert(tone.ratio >= 4.5)
    assert.equal(materialCaption({ pixels }, matte).color, tone.ink)
  }
}
assert.equal(materialTone([255, 255, 255, 255]).ink, 'black')
assert.equal(materialTone([255, 255, 255, 0]).ink, 'white')
await assert.rejects(materialStore(''))
await assert.rejects(inspectMedia(new Blob(['<html>'], { type: 'image/png' })))
await assert.rejects(inspectMedia(new Blob(['<svg>'], { type: 'image/svg+xml' })))
await assert.rejects(inspectMedia({ type: 'video/webm', size: 64 * 1024 * 1024 + 1 }))
await assert.rejects(inspectMedia({ type: 'image/jpeg', size: 16 * 1024 * 1024 + 1 }))
assert.equal(await inspectMedia(new Blob(['RIFF0000WEBP'], { type: 'image/webp' })), false)
assert.equal(await inspectMedia(new Blob(['0000ftyp'], { type: 'video/mp4' })), true)
console.log('PASS grayscale contrast combinations, owner, media signature and size checks')

// The transport handles bounded packets. The Rust host tests the actual
// decoder and profile authorization using separate synthetic media.
const bytes = Buffer.alloc(2 * 192 * 1024 + 19, 255)
bytes.write('RIFF0000WEBP')
const material = {
  owner: '14',
  epoch: 5,
  video: false,
  marker: 'ce7bde01-0123-4567-a898-e4012b9328f4',
  blob: new Blob([bytes], { type: 'image/webp' }),
}
const ticket = 'dc99cdd5-8573-4011-8c43-9c2cbe94764c'
const attempt = async (behavior, source = material) => {
  const control = new AbortController()
  const steps = []
  let written = 0
  const call = async (command, arg) => {
    assert.equal(command, 'migrateBackground')
    steps.push(arg.op)
    if (arg.op === 'begin') {
      assert.deepEqual(arg, {
        op: 'begin', epoch: 5, owner: 14, marker: material.marker, mime: 'image/webp', size: bytes.length,
      })
      return behavior === 'exists' ? null : ticket
    }
    assert.equal(arg.ticket, ticket)
    if (arg.op !== 'chunk') return true
    const body = Buffer.from(arg.data, 'base64')
    assert.equal(arg.offset, written)
    assert(body.length <= 192 * 1024)
    assert.deepEqual(body, bytes.subarray(written, written + body.length))
    written += body.length
    if (behavior === 'abort') control.abort()
    if (behavior === 'wrong-ack') return written + 1
    return written
  }
  const outcome = await transferBackground(source, call, control.signal).catch((error) => {
    if (error.name !== 'AbortError') throw error
    return false
  })
  return { outcome, steps }
}
assert.deepEqual(await attempt('copy'), {
  outcome: true, steps: ['begin', 'chunk', 'chunk', 'chunk', 'finish'],
})
assert.deepEqual(await attempt('exists'), { outcome: false, steps: ['begin'] })
for (const behavior of ['wrong-ack', 'abort'])
  assert.deepEqual(await attempt(behavior), { outcome: false, steps: ['begin', 'chunk', 'cancel'] })
for (const patch of [{ owner: '0' }, { epoch: -1 }, { marker: '../../bad' }, { video: true }])
  assert.deepEqual(await attempt('copy', { ...material, ...patch }), { outcome: false, steps: [] })
assert.deepEqual(Buffer.from(await material.blob.arrayBuffer()), bytes)
console.log('PASS WebView background handoff, bounded chunks, stale entries and cancellation')
