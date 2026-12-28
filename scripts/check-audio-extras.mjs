import assert from 'node:assert/strict'
import { marker } from '../src/analysis.mjs'
import { albumEdgeKey, keepsAlbumEdges, mediaWindow, transitionSeconds } from '../src/soundPlan.mjs'
import { preferences } from '../src/preferences.mjs'

const old = { bands: 12, gains: Array(12).fill(0) }
const t = { id: 'one', album: 'Set', artist: 'Test', seconds: 62 }
const u = { ...t, id: 'two' }
const untouched = { skipSilence: true, keepAlbumEdges: [albumEdgeKey(t)] }
const info = { [marker(u)]: { first: 3, last: 58 } }
assert(keepsAlbumEdges(u, untouched))
assert(!keepsAlbumEdges({ ...u, artist: 'Others' }, untouched))
assert(!keepsAlbumEdges({}, { keepAlbumEdges: [''] }))
assert.deepEqual(mediaWindow(u, untouched, info), { start: 0, end: 62, seconds: 62 })
assert.equal(mediaWindow(u, { skipSilence: true }, info).seconds, 55)
assert.equal(transitionSeconds({ gapless: true, fade: 2 }, t, u), 0)
assert.equal(transitionSeconds({ fade: 2 }, t, u), 2)
const prefs = { skipUnavailable: true, fadeCurve: 'equalPower', sleepFade: 6, replayGain: 'lufs', lufsTarget: -17 }
assert.deepEqual(preferences(prefs, old).settings, prefs)
assert.deepEqual(preferences({ fadeCurve: false, sleepFade: 13, lufsTarget: -7 }, old).settings, {})
console.log('PASS album edge protection, crossfade boundaries and transport preferences')

import { soundSnapshot, savedProfiles, profileTitle, profileLimit } from '../src/soundProfiles.mjs'
const original = { ...old, profile: 'Headphones', level: true, foo: 'private', gains: Array(12).fill(2) }
const snapshot = soundSnapshot(original)
original.gains[0] = 9
assert.equal(snapshot.gains[0], 2)
assert.equal(snapshot.level, true)
assert(!('foo' in snapshot))
assert(!('profile' in snapshot))
assert.equal(profileTitle('\n My   Sound \r'), 'My Sound')
const entry = { id: 'my-id', name: 'Test', eq: snapshot }
assert.deepEqual(savedProfiles([null, {}, { ...entry, eq: {} }, entry, entry]), [entry])
assert.equal(savedProfiles(Array.from({ length: 60 }, (_, i) => ({ ...entry, id: String(i), name: 'Test' + i }))).length, profileLimit)
console.log('PASS profile snapshots are independent, bounded and omit physical output corrections')

import { directTransport } from '../src/directTransport.mjs'
import { directSleepGain, scheduleSleep, sleepWindow } from '../src/sleepFade.mjs'
const automation = []
const parameter = {
  value: 1,
  cancelAndHoldAtTime: (t) => automation.push(['cancel', t]),
  setValueAtTime: (v, t) => automation.push(['hold', v, t]),
  linearRampToValueAtTime: (v, t) => automation.push(['ramp', v, t]),
}
const deadline = sleepWindow(8000, 1000, 5)
assert.deepEqual(deadline, { delay: 2, seconds: 5 })
assert.deepEqual(sleepWindow(3000, 1000, 5), { delay: 0, seconds: 2 })
const shortDirect = { at: 1000, from: 1, timing: sleepWindow(3000, 1000, 5) }
assert.equal(directSleepGain(shortDirect, 1000), 1)
assert.equal(directSleepGain(shortDirect, 2000), 0.5)
assert.equal(directSleepGain(shortDirect, 3200), 0)
assert.equal(directSleepGain({ at: 2000, from: 0.5 }, 2075), 0.75)
assert.equal(directSleepGain({ at: 2000, from: 0.5 }, 2300), 1)
assert.equal(sleepWindow(3000, 1000, 0), null)
scheduleSleep(parameter, 23, deadline)
assert.deepEqual(automation.at(-1), ['ramp', 0, 30])
assert.deepEqual(automation.at(-2), ['hold', 1, 25])
parameter.value = 0.3
scheduleSleep(parameter, 28, null)
assert.deepEqual(automation.slice(-2), [['cancel', 28], ['ramp', 1, 28.15]])
const operations = []
const transport = directTransport({ async call(op, session, ...args) {
  operations.push([op, ...args])
  return op === 'directStart' ? { session, format: { device: 'A' }, wave: { rate: 48000, frames: 96000, frame: 0 } } : true
} }, () => {}, () => {})
await transport.start({ file: 41 }, 'A', 0, 1)
transport.transientGain(0.5)
assert.deepEqual(operations.at(-1), ['directControl', 'gain', 0.125])
assert.equal(transport.current().volume, 0.25)
assert(!transport.current().levelEdited)
transport.command('gain', 0.6)
assert.deepEqual(operations.at(-1), ['directControl', 'gain', 0.3])
assert.equal(transport.current().volume, 0.6)
transport.transientGain(1)
assert.deepEqual(operations.at(-1), ['directControl', 'gain', 0.6])
transport.stop()
console.log('PASS sleep timeline, cancellation and transient WASAPI Direct gain preserve player volume')

import { graphic, graphicChange, chooseGrid, presetChange, extendedSizes } from '../src/equalizerGrid.mjs'
import { eqPlan } from '../src/dsp.mjs'
const legacy = { ...old, bands: 6, gains: Array.from({ length: 12 }, (_, i) => i), auto: true }
assert.deepEqual(graphic(legacy).gains, [0, 2, 4, 6, 8, 10])
assert.deepEqual(graphicChange(legacy, 2, -1).gains.slice(3, 6), [3, -1, 5])
let stepped = legacy
for (const size of extendedSizes) {
  stepped = { ...stepped, ...chooseGrid(stepped, size) }
  assert.equal(stepped.bands, 6)
  assert.equal(graphic(stepped).gains.length, size)
  assert.equal(graphic(stepped).hz.length, size)
  assert.equal(eqPlan(stepped, 48000).gains.length, size)
  stepped = { ...stepped, ...graphicChange(stepped, 1, -3) }
  assert.equal(graphic(stepped).gains[1], -3)
  assert.deepEqual(stepped.gains, legacy.gains)
}
assert.equal(graphic({ ...stepped, ...chooseGrid(stepped, 10) }).gains[1], -3)
assert.deepEqual(graphic({ ...stepped, ...chooseGrid(stepped, 6) }), graphic(legacy))
assert(graphic({ ...stepped, ...presetChange(stepped, old.gains) }).gains.every((v) => v === 0))
assert.deepEqual(preferences({}, stepped).eq.grids, stepped.grids)
assert.equal(preferences({}, { ...stepped, grids: { 31: [14] } }).eq.activeGrid, undefined)
assert.equal(eqPlan({ ...old, auto: true, bass: 7, peq: [{ hz: 90, db: 4, q: 1 }] }, 48000).preamp, -11)
assert(eqPlan({ ...old, auto: true, gains: Array(12).fill(3) }, 48000).preamp < -3)
assert(eqPlan(stepped, 32000).hz.every((v) => v < 16000))
console.log('PASS 6, 10, 12, 15, 31 independent EQ grids, safe imports, Nyquist and bass headroom')

import { soundOptions, stereoMatrix } from '../src/soundStage.mjs'
const stereo = { width: 1.5, mono: false, balance: 0.5, effect: 'Высокие частоты', treble: 7, room: 1.6, wet: 0, lofi: 0.4 }
assert.deepEqual(stereoMatrix({}), [1, 0, 0, 1])
assert.deepEqual(stereoMatrix({ mono: true, width: 2 }), [0.5, 0.5, 0.5, 0.5])
assert.deepEqual(stereoMatrix({ mono: true, balance: -1 }), [0.5, 0.5, 0, 0])
assert.deepEqual(stereoMatrix({ balance: 1 }), [0, 0, 0, 1])
const wide = stereoMatrix(stereo)
assert(wide[1] < 0 && wide[2] < 0 && wide[0] * 2 === wide[3])
assert(Math.abs(wide[2]) + Math.abs(wide[3]) <= 1)
assert.equal(eqPlan({ ...old, ...stereo, auto: true }, 48000).preamp, -7)
assert.equal(eqPlan({ ...old, ...stereo, effect: 'Без эффекта' }, 48000).preamp, 0)
assert.deepEqual(soundOptions(preferences({}, { ...old, ...stereo }).eq), soundOptions(stereo))
assert.deepEqual(soundOptions({ treble: '10', mono: 1, width: 3, room: 63, balance: Infinity }), soundOptions({}))
assert.equal(preferences({}, { ...old, ...stereo }).eq.effect, stereo.effect)
console.log('PASS mono fold, L/R balance, peak-safe stereo widening and effect controls')

import { parseApo, apoChange } from '../src/apo.mjs'
const apoText = '\uFEFF# comment\nPreamp: -2,5 dB\nFilter 1: ON PK Fc 80 Hz Gain +4 dB Q 0.9\nFilter 2: OFF PK Fc 120 Hz Gain 10 dB Q 1\nFilter: ON LS Fc 80 Hz Gain -4 dB Q 1\nInclude: local-test.txt\nFilter: ON PK Fc 25000 Hz Gain -3 dB Q 1\n'
const apo = parseApo(apoText)
assert.equal(apo.preamp, -2.5)
assert.equal(apo.accepted.length, 1)
assert.equal(apo.unsupported.length, 3)
assert.equal(apo.off, 1)
assert(!JSON.stringify(apo).includes('local-test.txt'))
assert.deepEqual(apoChange(apo, [3]), { preamp: -2.5, auto: false, peqBypass: false, peq: [{ hz: 80, db: 4, q: 0.9 }] })
assert.deepEqual(apoChange(parseApo('Preamp: 1.0 dB'), []), { preamp: 1, auto: false })
const many = parseApo('Filter: ON PK Fc 100 Hz Gain 0 dB Q 1\n'.repeat(7))
assert.throws(() => apoChange(many, [1, 2, 3, 4, 5, 6, 7]))
assert.equal(apoChange(many, [2, 7]).peq.length, 2)
assert.throws(() => apoChange(many, [0]))
assert.throws(() => parseApo('Filter: '.repeat(65536)))
assert.throws(() => parseApo('Filter: OFF PK\n'.repeat(1000)))
assert.throws(() => parseApo('Preamp: -50 dB'))
console.log('PASS APO preview, six-filter selection, disabled and unsupported lines, bounds and decimal commas')

import { dragPoint, responseAt } from '../src/peq.mjs'
const neighbor = [{ hz: 1000, db: 4, q: 1 }]
const moved = dragPoint(Math.log(1000 / 20) / Math.log(1000), 0.25, 12, 48000, neighbor)
assert.deepEqual(moved, { hz: 1000, db: 2 })
assert(Math.abs(responseAt([...neighbor, { ...moved, q: 2 }], 48000, moved.hz) - 6) < 1e-8)
assert.deepEqual(dragPoint(10, -3, 24, 32000, []), { hz: 15999, db: 12 })
assert.deepEqual(dragPoint(-1, 2, 12, 48000, []), { hz: 20, db: -12 })
console.log('PASS PEQ pointer coordinates account for overlapping bands and output Nyquist limit')

import { audioMeter } from '../src/audioMeasure.mjs'
import { loudnessCorrection, levelMode } from '../src/dsp.mjs'
const tone = (rate, seconds, hz, amplitude) => Float32Array.from(
  { length: Math.round(rate * seconds) }, (_, i) => amplitude * Math.sin(2 * Math.PI * hz * i / rate),
)
for (const rate of [44100, 48000, 96000]) {
  const meter = audioMeter(rate, 2)
  const left = tone(rate, 1, 1000, 0.1)
  const right = left.map((v) => -v)
  const silence = new Float32Array(rate)
  meter.push([silence, silence])
  for (let i = 0; i < left.length; i += 1997)
    meter.push([left.subarray(i, i + 1997), right.subarray(i, i + 1997)])
  meter.push([silence, silence])
  const result = meter.finish()
  // Thirteen 400 ms windows reach the signal, their combined weight is ten full windows.
  assert(Math.abs(result.lufs + 20 - 10 * Math.log10(10 / 13)) < 0.16, JSON.stringify(result))
  assert(Math.abs(result.samplePeak - 0.1) < 0.001)
  assert(result.interPeak >= result.samplePeak)
  assert(result.first > 0.85 && result.first < 1)
  assert(result.last > 2 && result.last < 2.2)
  assert.equal(result.duration, 3)
  const mono = audioMeter(rate, 1)
  mono.push([left])
  assert(Math.abs(mono.finish().lufs + 23.01) < 0.09)
}
const meter = audioMeter(48000, 1)
meter.push([Float32Array.of(0, -0.5, 0.5)])
meter.push([Float32Array.of(0.5, -0.5, 0)])
const peaks = meter.finish()
assert(peaks.interPeak > peaks.samplePeak)
const quietMeter = audioMeter(48000, 1)
quietMeter.push([new Float32Array(48000)])
assert.equal(quietMeter.finish().lufs, null)
assert.equal(levelMode({ normalize: true, replayGain: 'lufs' }), 'lufs')
assert.equal(loudnessCorrection(null, -16), null)
assert.equal(loudnessCorrection({ lufs: null, samplePeak: 0, interPeak: 0 }, -16), null)
assert(loudnessCorrection({ lufs: -27, samplePeak: 0.7, interPeak: 1.2 }, -16).gain * 1.2 <= 10 ** (-1 / 20) + 1e-8)
assert.equal(loudnessCorrection({ lufs: -30, samplePeak: 0.1, interPeak: 0.1 }, -16).gain, 10 ** (6 / 20))
console.log('PASS gated integrated loudness, chunk-independent stereo, sample vs inter-sample peaks and ceiling')

import { analyseWave, fetchSlice } from '../src/waveMeasure.mjs'
function pcmFixture(bits, channels = 2, seconds = 1, rate = 48000, tag = 1) {
  const block = channels * (bits / 8)
  const n = Math.round(seconds * rate)
  const bytes = Buffer.alloc(54 + n * block)
  bytes.write('RIFF')
  bytes.writeUInt32LE(bytes.length - 8, 4)
  bytes.write('WAVEJUNK', 8)
  bytes.writeUInt32LE(1, 16)
  bytes.write('fmt ', 22)
  bytes.writeUInt32LE(16, 26)
  bytes.writeUInt16LE(tag, 30)
  bytes.writeUInt16LE(channels, 32)
  bytes.writeUInt32LE(rate, 34)
  bytes.writeUInt32LE(rate * block, 38)
  bytes.writeUInt16LE(block, 42)
  bytes.writeUInt16LE(bits, 44)
  bytes.write('data', 46)
  bytes.writeUInt32LE(n * block, 50)
  for (let i = 0; i < rate && i < n; i++) {
    const value = Math.round((2 ** (bits - 1) - 1) * 0.1 * Math.sin(2 * Math.PI * 1000 * i / rate))
    bytes.writeIntLE(value, 54 + i * block, bits / 8)
    if (channels > 1) bytes.writeIntLE(-value, 54 + i * block + bits / 8, bits / 8)
  }
  return bytes
}
const sourceOf = (data) => async (from, size) => data.subarray(from, from + size)
for (const bits of [16, 24, 32]) {
  const wave = pcmFixture(bits)
  const value = await analyseWave(sourceOf(wave))
  assert.equal(value.rate, 48000)
  assert(Math.abs(value.lufs + 20) < 0.08)
  assert(Math.abs(value.samplePeak - 0.1) < 0.001)
  assert.equal(value.duration, 1)
  await assert.rejects(() => analyseWave(sourceOf(wave.subarray(0, -19))))
}
assert.equal(await analyseWave(sourceOf(Buffer.from('other'))), null)
assert.equal(await analyseWave(sourceOf(pcmFixture(32, 1, 1, 48000, 3))), null)
const longFile = pcmFixture(16, 1, 725, 8000)
let requests = 0, progress = 0
const result = await analyseWave(async (start, bytes) => {
  requests++
  assert(bytes <= 1024 * 1024)
  return longFile.subarray(start, start + bytes)
}, (percent) => { assert(percent >= progress && percent <= 100); progress = percent })
assert.equal(result.duration, 725)
assert(requests >= 11)
assert.equal(progress, 100)
assert(result.last > 1 && result.last < 1.2)
await assert.rejects(() => analyseWave(async (start, size) => {
  if (start > 0) throw new DOMException('Aborted', 'AbortError')
  return longFile.subarray(0, size)
}), { name: 'AbortError' })
const slice = await fetchSlice('local', 5, 3, async (_, options) => {
  assert.equal(options.headers.Range, 'bytes=5-7')
  return new Response(new Uint8Array([0, 1, 2]), { status: 206, headers: { 'Content-Length': '3' } })
})
assert.deepEqual(slice, new Uint8Array([0, 1, 2]))
await assert.rejects(() => fetchSlice('local', 0, 1, async () => new Response(new Uint8Array(1024))))
await assert.rejects(() => fetchSlice('local', 0, 1, async () =>
  new Response(new Uint8Array(64), { status: 206, headers: { 'Content-Length': '64' } })))
console.log('PASS streaming RIFF, PCM16/24/32, odd chunks, bounded reads, cancellation and synthetic 12+ minute file')

import { validatedMeasurements } from '../src/analysis.mjs'
const local = { file: 'one', id: 'local-one', digest: 'a'.repeat(64), seconds: 725 }
const version = marker(local)
assert.notEqual(version, marker({ ...local, digest: 'b'.repeat(64) }))
assert.notEqual(version, marker({ ...local, file: 'cloud-one' }))
assert.notEqual(version, marker({ ...local, changed: true }))
assert.deepEqual(validatedMeasurements({ [version]: { ...result, path: 'test' }, other: result }), { [version]: result })
assert.deepEqual(validatedMeasurements({ [version]: { ...result, lufs: Infinity } }), {})
assert.deepEqual(validatedMeasurements({ [version]: { ...result, first: 4000 } }), {})
assert.deepEqual(validatedMeasurements({ [version]: { ...result, interPeak: 0.0001 } }), {})
console.log('PASS cache invalidation follows local content versions and strips unofficial fields')
