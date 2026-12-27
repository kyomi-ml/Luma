import { EventEmitter } from 'node:events'
import { PassThrough } from 'node:stream'
import assert from 'node:assert/strict'
import { setImmediate as tick } from 'node:timers/promises'
import { direct } from '../desktop/direct.mjs'
import { directTransport } from '../src/directTransport.mjs'

// Real main-process protocol over fake pipes. No WASAPI session, playback, account or network.
const files = Object.assign(Object.create(null), {
  song: 'D:\\tests\\Аудио.wav',
  other: 'D:\\tests\\not-wav.mp3',
  injection: 'D:\\tests\\a\nb.wav',
  network: '\\\\host\\share\\song.wav',
})
const track = { file: 'song', title: 'mock source' }
const children = []
const signals = []
const states = []
const exits = []
let calls = []
const service = direct(
  '.',
  files,
  (name, data) => {
    signals.push([name, data])
    transport.event(name, data)
  },
  (file, args, opts) => {
    assert.deepEqual(args, ['--direct'])
    assert(opts.windowsHide)
    assert(file.endsWith('noctlume-output.exe'))
    const child = new EventEmitter()
    child.stdin = new PassThrough()
    child.stdout = new PassThrough()
    child.kill = () => {
      child.killed = true
      child.emit('close')
    }
    children.push(child)
    return child
  },
)
const api = {
  async call(name, ...args) {
    calls.push(name)
    if (name === 'directStart') return service.start(...args)
    if (name === 'directStop') return service.stop(...args)
    if (name === 'directControl') return service.control(...args)
    throw Error(name)
  },
}
const transport = directTransport(
  api,
  (s) => states.push(s),
  (...args) => exits.push(args),
)
const session = crypto.randomUUID()
for (const key of [files.song, 'other', 'injection', 'network', '__proto__', null]) {
  assert.throws(() => service.start(session, key, 'device', 0, 0.2))
}
for (const v of [0.26, 1, Infinity, NaN, null, -1]) {
  assert.throws(() => service.start(session, 'song', 'device', 0, v))
}
assert.equal(children.length, 0)
const header = 'wave 48000 24 24 480000 48000\n'
const ready = 'ready 48000 32 24 768 160000 Устройство\n'
for (const bad of [
  ready,
  header + 'ready 44100 32 24 768 160000 name\n',
  header + 'ready 48000 16 16 768 160000 name\n',
]) {
  const opening = service.start(session, 'song', 'device', 0, 0.1)
  children.at(-1).stdout.write(bad)
  await assert.rejects(opening)
  assert(!service.active())
}
const first = transport.start(track, 'device', 1, 0.88)
const child = children.at(-1)
assert(transport.current().loading)
assert.equal(transport.current().volume, 0.25)
assert.equal(child.stdin.read().toString(), files.song + '\ndevice\n1000\n250000\n')
assert(!service.control(session, 'play'))
assert(!service.stop('wrong'))
const bytes = Buffer.from(header + ready)
child.stdout.write(bytes.subarray(0, bytes.length - 3))
assert.equal(child.stdin.read(), null)
child.stdout.write(bytes.subarray(bytes.length - 3))
await first
assert.equal(child.stdin.read().toString(), 'play\n')
child.stdout.write('state 1 50000 250000\n')
const info = transport.current()
assert.equal(info.format.device, 'Устройство')
assert.equal(info.playing, true)
assert.equal(info.elapsed, 50000 / 48000)
assert(!service.control(info.session, 'seek', -1))
assert(!service.control(info.session, 'gain', NaN))
assert(!service.control(info.session, 'unknown', true))
transport.command('gain', 1)
transport.command('seek', 200)
transport.command('pause')
assert.equal(child.stdin.read().toString(), 'gain 1000000\nseek 479999\npause\n')
child.stdout.write('state 0 479999 1000000\n')
assert.equal(transport.current().playing, false)
assert.equal(transport.current().gain, 1)
child.stdout.write('ended\n')
assert.equal(exits.at(-1)[1], 'ended')
assert.equal(transport.current(), null)
assert(!service.active())

const pending = transport.start(track, 'device', 0, 0)
const cancelled = children.at(-1)
transport.stop()
await pending
assert(cancelled.killed)
assert.equal(exits.at(-1)[1], 'stopped')
const second = transport.start(track, 'device', 0, 0)
const live = children.at(-1)
assert(live.stdin.read().toString().endsWith('\n0\n0\n'))
live.stdout.write(header + ready)
await second
transport.event('directState', { session: info.session, reason: 'lost' })
assert(transport.current())
cancelled.stdout.write(header + ready)
live.kill()
assert.equal(transport.current(), null)
assert.equal(exits.at(-1)[1], 'lost')
const stale = transport.start(track, 'device', 0, 0.17)
const old = children.at(-1)
old.stdout.write(header + ready)
transport.stop()
await stale
assert.equal(old.stdin.read()?.toString().includes('play'), false)
const disconnected = transport.start(track, 'device', 0, 0.22)
const last = children.at(-1)
last.stdout.write(header + ready)
await disconnected
transport.event('service-down')
assert(last.killed)
assert.equal(transport.current(), null)
await tick()
assert(!service.active())
assert(calls.includes('directStop') && signals.length && states.length)
console.log(
  'PASS WASAPI Direct protocol, exact rate, gain cap, pause, seek, stale replies, failure and cancellation',
)
