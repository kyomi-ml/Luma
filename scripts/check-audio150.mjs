import assert from 'node:assert/strict'
import { EventEmitter } from 'node:events'
import { PassThrough } from 'node:stream'
import { setImmediate as tick } from 'node:timers/promises'
import { parseBuffer } from 'music-metadata'
import { wasapi } from '../desktop/wasapi.mjs'
import { readGain } from '../desktop/replayGain.mjs'
import { output } from '../src/output.js'
import { filters, eqPlan, levelMode, correction } from '../src/dsp.mjs'
import { preferences } from '../src/preferences.mjs'

// A STREAMINFO block plus comments, no samples or physical device.
function metadata(tags) {
  function field(text) {
    const bytes = Buffer.from(text)
    const length = Buffer.alloc(4)
    length.writeUInt32LE(bytes.length)
    return Buffer.concat([length, bytes])
  }
  const header = Buffer.alloc(42)
  header.write('fLaC')
  header[7] = 34
  header.writeUInt16BE(4096, 8)
  header.writeUInt16BE(4096, 10)
  header.writeUInt32BE(48000 * 4096 + 512 + 15 * 16, 18)
  const count = Buffer.alloc(4)
  count.writeUInt32LE(tags.length)
  const comments = Buffer.concat([field('test'), count, ...tags.map(field)])
  const prefix = Buffer.alloc(4)
  prefix[0] = 0x84
  prefix.writeUIntBE(comments.length, 1, 3)
  return Buffer.concat([header, prefix, comments])
}
const audio = await parseBuffer(
  metadata([
    'REPLAYGAIN_TRACK_GAIN=-6.00 dB',
    'REPLAYGAIN_TRACK_PEAK=0.8000',
    'REPLAYGAIN_ALBUM_GAIN=+2.00 dB',
    'REPLAYGAIN_ALBUM_PEAK=0.9000',
  ]),
  { mimeType: 'audio/flac' },
  { skipCovers: true },
)
const tags = readGain(audio.common)
assert.deepEqual(tags, { track: { db: -6, peak: 0.8 }, album: { db: 2, peak: 0.9 } })
assert.equal(correction(tags, 'track').gain, 10 ** (-6 / 20))
assert.equal(correction(tags, 'album').gain, 1 / 0.9)
assert.equal(correction({ track: tags.track }, 'album').source, 'track')
assert.equal(correction(tags, 'adaptive'), null)
assert.equal(correction({ track: { db: Infinity } }, 'track'), null)
assert.equal(correction({ track: { db: 54 } }, 'track').gain, 10 ** (6 / 20))
assert.equal(levelMode({ normalize: false, replayGain: 'album' }), 'off')
assert.equal(levelMode({ normalize: true }), 'adaptive')
const bell = { hz: 1024, db: 5, q: 1.5 }
const eq = {
  bands: 6,
  gains: [2, 12, ...Array(10).fill(0)],
  auto: true,
  peq: [bell, { ...bell, hz: 18000 }, { ...bell, q: 0 }],
}
assert.equal(eqPlan(eq, 32000).preamp, -7)
assert.equal(eqPlan(eq, 48000).preamp, -12)
assert.equal(filters(Array(20).fill(bell)).length, 6)
assert.equal(
  filters([
    { ...bell, db: NaN },
    { ...bell, hz: 0 },
    { ...bell, q: 13 },
  ]).length,
  0,
)
const prefs = preferences({ normalize: true, replayGain: 'album' }, eq, 0)
assert.equal(prefs.settings.replayGain, 'album')
assert.deepEqual(prefs.eq.peq, eq.peq.slice(0, 2))

// Fake child pipes test the real line protocol and stale packet rejection without launching any process.
let child
const events = []
const renderer = wasapi(
  'synthetic',
  (name, data) => events.push([name, data]),
  () => {
    child = new EventEmitter()
    child.stdin = new PassThrough()
    child.stdout = new PassThrough()
    child.kill = () => child.emit('exit')
    return child
  },
)
const ready = renderer.exclusive(48000)
const line = Buffer.from('ready 48000 32 24 768 160000 Тест\n')
child.stdout.write(line.subarray(0, line.length - 2))
child.stdout.write(line.subarray(line.length - 2))
const info = await ready
assert.deepEqual(
  { ...info, session: '' },
  { session: '', device: 'Тест', valid: 24, bits: 32, rate: 48000, frames: 768, periodMs: 16 },
)
const silence = new Float32Array(2048)
assert(!renderer.pcm('old', silence))
assert(!renderer.pcm(info.session, new Float32Array(3)))
assert(renderer.pcm(info.session, silence))
assert.equal(child.stdin.read().length, 8192)
child.stdout.write('started\n')
child.kill()
assert.deepEqual(events, [
  ['outputStarted', info.session],
  ['outputLost', info.session],
])
const mismatch = renderer.exclusive(44100)
child.stdout.write('ready 48000 32 24 768 160000 test\n')
await assert.rejects(mismatch)
assert.equal(events.length, 2)

let node,
  listener,
  stopFailed = false,
  restored,
  blocked,
  packets = 0
globalThis.AudioWorkletNode = class {
  constructor() {
    node = this
    this.port = { close() {} }
  }
  disconnect() {}
}
const context = {
  sampleRate: 48000,
  audioWorklet: { addModule: async () => {} },
  setSinkId: async (id) => {
    context.sinkId = id
  },
}
globalThis.window = {
  music: {
    events: (cb) => {
      listener = cb
      return () => {
        listener = null
      }
    },
    async call(name, value) {
      if (name === 'exclusive') {
        if (!value && stopFailed) throw Error('offline')
        return value ? info : undefined
      }
      assert.equal(name, 'pcm')
      assert.equal(value, info.session)
      packets++
      if (blocked) await blocked
      return true
    },
  },
}
const route = output(context, { connect() {}, disconnect() {} })
await route(true, (ok) => {
  restored = ok
})
assert.equal(route.status().running, false)
listener('outputStarted', 'other')
assert.equal(route.status().running, false)
listener('outputStarted', info.session)
assert.equal(route.status().running, true)
const stalled = Promise.withResolvers()
blocked = stalled.promise
for (let i = 0; i < 15; i++) node.port.onmessage({ data: silence })
assert.equal(packets, 1)
assert.equal(route.status().dropped, 8)
stalled.resolve()
await tick()
assert.equal(route.status().accepted, 7)
stopFailed = true
listener('service-down')
await tick()
assert.equal(restored, true)
assert.equal(context.sinkId, '')
assert.equal(route.status(), null)
assert.equal(listener, null)
assert.equal(node.port.onmessage, null)
console.log(
  'PASS synthetic FLAC tags, ReplayGain peak, PEQ, PCM format, session, bounded queue and sink recovery',
)
