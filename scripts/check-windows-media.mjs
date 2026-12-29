import assert from 'node:assert/strict'
import { createMediaBridge, browserControls } from '../src/windowsMedia.mjs'

const flush = () => new Promise(resolve => setImmediate(resolve))
const sent = [], artwork = [], actions = []
const track = {
  id: 'secret-id', title: 'Pulse', artist: 'Silver', album: 'Signals', seconds: 100,
  cover: 'https://avatars.yandex.net/get-music-content/1234/random-id/400x400',
}
const player = {
  queue: [track], active: track, playing: true, elapsed: 2, duration: 100, rate: 1, playId: 1,
  step: value => actions.push(['step', value]), toggle: () => actions.push(['toggle']),
  seek: time => actions.push(['seek', time]),
}
let time = 0, native = true
const fallback = []
const adapter = createMediaBridge({
  now: () => time,
  call: async (method, value) => {
    sent.push([method, value])
    return { smtc: native }
  },
  browser: (state, handler) => fallback.push([state, handler]),
  thumbnail: (url, signal) => new Promise((ok) => artwork.push({ url, signal, ok })),
})
const mirror = track.cover.replace('avatars.', 'music-avatars.music.')
adapter.sync({ ...player, active: { ...track, cover: mirror } }, {}, 3)
await flush()
const first = sent[0][1]
assert.equal(first.title, 'Pulse')
assert.equal(first.status, 'playing')
assert.doesNotMatch(JSON.stringify(first), /secret-id|random-id|https|cover|mediaKey/)
assert.equal(artwork.length, 1)
assert.equal(artwork[0].url, track.cover)
time = 100
adapter.sync({ ...player, elapsed: 2.1 }, {}, 3)
time = 200
adapter.sync({ ...player, elapsed: 2.2 }, {}, 3)
assert.equal(sent.length, 1, 'do not submit every playback tick')
adapter.sync({ ...player, elapsed: 42, seekId: 1 }, {}, 3)
assert.equal(sent[1][1].position, 42)
assert.equal(sent[1][1].serial, first.serial)
const syncLine = (line, settings = { smoothLyrics: true }, p = player) => adapter.sync(p, settings, 3, line)
syncLine('Timed 1?')
await flush()
const withLine = sent.at(-1)[1]
assert.equal(withLine.line, 'Timed 1?')
assert.equal(withLine.artist, track.artist)
assert.equal(withLine.serial, first.serial)
const lineCount = sent.length
syncLine('Timed 1?')
assert.equal(sent.length, lineCount, 'same caption should not trigger a frame update')
syncLine('Timed 2')
await flush()
assert.equal(sent.at(-1)[1].line, 'Timed 2')
assert.equal(artwork.length, 1, 'lyric changes must not cancel or re-fetch the thumbnail')
assert.ok(!artwork[0].signal.aborted)
syncLine('Timed 2', {})
assert.ok(!sent.at(-1)[1].line)
syncLine('C:\\Private\\name.txt')
assert.ok(!sent.at(-1)[1].line)
syncLine('Timed 3', { smoothLyrics: true }, { ...player, playing: false })
assert.ok(!sent.at(-1)[1].line)
syncLine('Timed 4', { smoothLyrics: true, privateMode: true })
await flush()
const hidden = sent.at(-1)[1]
assert.ok(!hidden.line)
assert.equal(hidden.title, 'Luma')
assert.equal(hidden.private, true)
assert.doesNotMatch(JSON.stringify(hidden), /Pulse|Silver|Signals|secret-id|random-id/)
assert.ok(artwork[0].signal.aborted)
artwork[0].ok('ignored')
await flush()
assert.ok(sent.every(([name]) => name === 'mediaSync'))
const packet = { epoch: 3, serial: hidden.serial, sequence: 1, action: 'seek', position: 108 }
assert.equal(adapter.command({ ...packet, serial: first.serial }), false)
assert.equal(adapter.command({ ...packet, epoch: 1 }), false)
assert.equal(adapter.command(packet), true)
assert.equal(adapter.command(packet), false)
assert.deepEqual(actions, [['seek', 100]])
assert.equal(adapter.command({ ...packet, sequence: 2, action: 'next' }), true)
assert.equal(adapter.command({ ...packet, sequence: 3, action: 'next' }), true)
assert.equal(adapter.command({ ...packet, sequence: 4, action: 'unknown' }), false)
assert.deepEqual(actions.slice(-2), [['step', 1], ['step', 1]])
const art = 'nm://app/files/art-' + 'a'.repeat(64)
const local = { ...track, id: 'local-wave', file: 'secret-file', titleFromFile: false, cover: art }
adapter.sync({ ...player, active: local, elapsed: 7 }, { language: 'en' }, 3)
await flush()
assert.equal(artwork.at(-1).url, art)
assert.equal(sent.at(-1)[1].en, true)
const serial = sent.at(-1)[1].serial
artwork.at(-1).ok('encoded')
await flush()
assert.deepEqual(sent.at(-1), ['mediaArt', { epoch: 3, serial, png: 'encoded' }])
adapter.sync({ ...player, active: local, privateTrack: true }, {}, 3)
await flush()
assert.equal(sent.at(-1)[1].title, 'Luma')
native = false
adapter.sync({ ...player, playing: false, active: { ...local, titleFromFile: true } }, {}, 4)
await flush()
assert.equal(fallback.at(-1)[0].title, 'Luma')
assert.doesNotMatch(JSON.stringify(fallback.at(-1)[0]), /Pulse|Silver|Signals|secret-id|secret-file|art-/)
assert.equal(fallback.at(-1)[1]('play'), true)
adapter.dispose()
assert.equal(fallback.at(-1)[0], null)
assert.equal(adapter.command(packet), false)
assert.equal(sent.at(-1)[1].status, 'stopped')
assert.equal(sent.at(-1)[1].private, true)

const handlers = {}
const session = {
  setActionHandler(name, fn) { handlers[name] = fn },
  setPositionState(info) { this.position = info },
}
const browser = browserControls(session, class { constructor(info) { Object.assign(this, info) } })
const calls = []
browser(first, (...args) => calls.push(args))
assert.equal(session.metadata.title, 'Pulse')
assert.equal(session.playbackState, 'playing')
assert.equal(session.position.duration, 100)
handlers.seekto({ seekTime: 9 })
assert.deepEqual(calls.at(-1), ['seek', 9])
browser({ ...first, status: 'paused', canSeek: false, canNext: false, canPlay: true, canPause: false }, () => {})
assert.equal(handlers.seekto, null)
assert.equal(handlers.nexttrack, null)
assert.equal(handlers.pause, null)
assert.equal(typeof handlers.play, 'function')
assert.equal(session.position, undefined)
browser(hidden, () => {})
assert.equal(session.metadata.title, 'Luma')
assert.equal(session.metadata.artwork.length, 0)
browser(null)
assert.equal(session.metadata, null)
assert.equal(session.playbackState, 'none')
assert.equal(session.position, undefined)
assert.ok(Object.values(handlers).every(fn => fn === null))
console.log('PASS Windows playback state, scrubbed metadata, delayed local artwork, stale and rapid commands, browser fallback')

const delayed = [], updates = []
const racing = createMediaBridge({
  call: (name, value) => new Promise(resolve => delayed.push({ name, value, resolve })),
  browser: value => updates.push(value?.title),
  thumbnail: () => { throw Error('A stale cover must not start') },
})
racing.sync(player, {}, 1)
racing.sync({ ...player, privateTrack: true }, {}, 1)
delayed[1].resolve(null)
delayed[0].resolve({ smtc: true, active: true })
await flush()
assert.deepEqual(updates, ['Luma'])
racing.sync({ ...player, active: { ...track, title: 'After' } }, {}, 2)
racing.dispose()
delayed[2].resolve(null)
delayed[3].resolve(null)
await flush()
assert.ok(!updates.includes('After'))
assert.ok(!updates.includes('Pulse'))
console.log('PASS late media acknowledgements cannot republish data after privacy changes or unmount')

// A restored item can have a descriptive length before there is a source to
// seek. A repeat-one preview is not a user-selected Next target either.
const callsBefore = actions.length
let source = { ...player, playing: false, canSeek: false, nextSlot: 0, manualNextSlot: -1 }
let ready = false
const permissions = []
const bridge = createMediaBridge({
  call: async (method, state) => {
    if (method === 'mediaSync') permissions.push(state)
    return { smtc: ready, active: false, thumbbar: false }
  },
  browser, thumbnail: async () => {},
})
bridge.sync(source, {}, 7)
await flush()
assert.equal(handlers.seekto, null)
assert.equal(handlers.nexttrack, null)
assert.equal(session.position, undefined)
assert.equal(permissions.at(-1).canSeek, false)
assert.equal(permissions.at(-1).canNext, false)
source = { ...source, playing: true, canSeek: true, manualNextSlot: 1 }
bridge.sync(source, {}, 7)
await flush()
assert.equal(permissions.at(-1).canNext, true)
assert.equal(permissions.at(-1).canSeek, true)
const oldSeek = handlers.seekto
const oldNext = handlers.nexttrack
oldSeek({ seekTime: 50 })
oldNext()
assert.deepEqual(actions.slice(callsBefore), [['seek', 50], ['step', 1]])
source = { ...source, playId: 2, active: { ...track, id: 'other', cover: mirror } }
bridge.sync(source, {}, 7)
await flush()
assert.deepEqual(session.metadata.artwork, [{ src: track.cover }])
oldSeek({ seekTime: 3 })
oldNext()
assert.equal(actions.length, callsBefore + 2, 'Delayed browser action targeted a different recording')
const pendingSeek = handlers.seekto
ready = true
bridge.sync({ ...source, elapsed: 40, seekId: 3 }, {}, 7)
await flush()
assert.equal(session.metadata, null)
assert.equal(handlers.seekto, null)
pendingSeek({ seekTime: 30 })
assert.equal(actions.length, callsBefore + 2, 'Late browser action survived native takeover')
bridge.dispose()
const blocked = browserControls({
  set metadata(_) { throw Error('Unsupported metadata') },
  set playbackState(_) { throw Error('Unsupported playback') },
  setActionHandler() { throw Error('Unavailable') },
  setPositionState() { throw Error('Unavailable') },
}, undefined)
assert.doesNotThrow(() => blocked(first, () => {}))
assert.doesNotThrow(() => blocked(null))
console.log('PASS browser controls follow the current stream, manual Next slot and session lifetime')
