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
