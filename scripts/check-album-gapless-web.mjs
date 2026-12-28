import assert from 'node:assert/strict'
import { resolve } from 'node:path'
import { build } from 'esbuild'
import { chromium } from 'playwright-core'
import { origin } from './web-audio-fixture.mjs'
import { albumPair } from '../src/soundPlan.mjs'

// Uneven lengths cross both render quanta and PCM read boundaries. The nonzero
// pattern makes a single skipped, doubled or silent sample observable.
const rate = 48000
const lengths = [110403, 71411, 64117]
function wave(frames, index, bits = 16, channels = 2, sampleRate = rate) {
  const width = bits / 8
  const bytes = width * channels
  const raw = Buffer.alloc(44 + bytes * frames)
  raw.write('RIFF')
  raw.writeUInt32LE(raw.length - 8, 4)
  raw.write('WAVEfmt ', 8)
  raw.writeUInt32LE(16, 16)
  raw.writeUInt16LE(1, 20)
  raw.writeUInt16LE(channels, 22)
  raw.writeUInt32LE(sampleRate, 24)
  raw.writeUInt32LE(bytes * sampleRate, 28)
  raw.writeUInt16LE(bytes, 32)
  raw.writeUInt16LE(bits, 34)
  raw.write('data', 36)
  raw.writeUInt32LE(bytes * frames, 40)
  for (let frame = 0; frame < frames; frame++) {
    const level = (512 * (index + 1) + frame % 127) * 2 ** (bits - 16)
    raw.writeIntLE(level, 44 + bytes * frame, width)
    if (channels === 2) raw.writeIntLE(-level, 44 + bytes * frame + width, width)
  }
  return raw
}
const files = [
  ...lengths.map((n, i) => wave(n, i)), wave(65105, 0, 16, 2, 44100), wave(8 * rate + 251, 0),
  wave(29613, 0, 24, 1, 44100), wave(24817, 1, 32, 1, 44100),
]
const local = k => ({ id: 'local-' + k, file: k, artist: 'A', album: 'B', format: 'WAV · Lossless' })
assert(albumPair(local('one'), local('two'), { adaptiveTransition: true }))
for (const other of [local('cloud-2'), { ...local('2'), changed: true }, { ...local('2'), format: 'MP3' },
  { ...local('two'), album: 'C' }, { ...local('two'), audio: 'external' }, null])
  assert(!albumPair(local('one'), other, { gapless: true }))
for (const settings of [{ gapless: false }, { skipSilence: true }, { slowed: true }, { rate: 1.1 }])
  assert(!albumPair(local('one'), local('two'), { gapless: true, ...settings }))
const bundle = await build({
  stdin: {
    resolveDir: resolve(import.meta.dirname, '..'),
    contents: `
      import { createElement, useState } from 'react'
      import { createRoot } from 'react-dom/client'
      import { engine, usePlayer } from './src/player'
      import { AlbumPcm } from './src/albumPcm.mjs'
      function Player() {
        const [settings, update] = useState({ gapless: true, autoplay: false, pauseDisconnect: true })
        const change = patch => update(old => ({ ...old, ...patch }))
        window.change = change
        window.p = usePlayer({ settings, change, notice() {}, chart: [], files: window.rows, resolve: t => t })
        return null
      }
      window.engine = engine
      window.AlbumPcm = AlbumPcm
      window.root = createRoot(document.getElementById('root'))
      root.render(createElement(Player))
    `,
  },
  write: false,
  bundle: true,
  define: { 'process.env.NODE_ENV': '"production"' },
})
const capture = `
  registerProcessor('capture', class extends AudioWorkletProcessor {
    constructor() {
      super()
      this.data = [[], []]
      this.port.onmessage = () => { this.port.postMessage(this.data); this.data = null }
    }
    process(inputs) {
      if (!this.data) return false
      for (let i = 0; i < 2; i++) this.data[i].push(...(inputs[0][i] || new Float32Array(128)))
      return true
    }
  })
`
const browser = await chromium.launch({
  ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
  headless: true,
  args: ['--disable-background-networking', '--mute-audio', '--autoplay-policy=no-user-gesture-required'],
})
try {
  const page = await browser.newPage({ serviceWorkers: 'block' })
  const errors = []
  let breakBlock = false
  const reads = []
  page.on('pageerror', (error) => errors.push(error.message))
  page.setDefaultTimeout(10500)
  await page.routeWebSocket('**/*', socket => socket.close())
  await page.route('**/*', async route => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== origin || req.method() !== 'GET') return route.abort()
    if (url.pathname === '/') return route.fulfill({ contentType: 'text/html', body: '<!doctype html><div id="root"></div>' })
    const raw = files[/^\/files\/(\d)$/.exec(url.pathname)?.[1]]
    if (!raw) return route.abort()
    const range = /^bytes=(\d+)-(\d*)$/.exec(req.headers().range)
    const from = range ? Number(range[1]) : 0
    const to = range?.[2] ? Math.min(Number(range[2]), raw.length - 1) : raw.length - 1
    if (range?.[2]) {
      reads.push([url.pathname, from, to + 1 - from])
      if (breakBlock && from > 44) {
        breakBlock = false
        return route.fulfill({ status: 503 })
      }
    }
    const headers = { 'accept-ranges': 'bytes', 'content-length': String(to + 1 - from) }
    if (range) headers['content-range'] = 'bytes ' + from + '-' + to + '/' + raw.length
    return route.fulfill({ status: range ? 206 : 200, contentType: 'audio/wav', headers, body: raw.subarray(from, to + 1) })
  })
  await page.goto(origin)
  await page.evaluate(({ lengths, rate }) => {
    window.AudioContext = class extends AudioContext {
      constructor() { super({ sampleRate: rate, sinkId: { type: 'none' } }) }
    }
    window.rows = lengths.map((n, i) => ({
      id: 'local-' + i, file: String(i), format: 'WAV', artist: 'Test', album: 'PCM', title: 'Row ' + i,
      seconds: n / rate,
    }))
    window.ready = () => engine.tracks.some(s => s.pcm.armed && s.pcm.readyState === 4)
    window.idle = () => engine.tracks.every(s => !s.pcm.run && s.audio.paused)
    window.longTrack = { ...rows[0], file: '4', id: 'local-4', seconds: 8 + 251 / rate }
    window.holdRead = () => {
      const request = window.fetch
      window.held = false
      window.fetch = (url, opts) => {
        if (url.endsWith('/files/0') && opts.headers.Range) {
          window.fetch = request
          window.held = true
          return new Promise((_, reject) => opts.signal.addEventListener('abort', () => reject(opts.signal.reason)))
        }
        return request(url, opts)
      }
    }
    window.music = {
      events() { return () => {} },
      async call(name, key) {
        if (name === 'fileUrl') return location.origin + '/files/' + key
        if (name === 'storageWrite') return
        throw Error('Unexpected request ' + name)
      },
    }
  }, { lengths, rate })
  await page.addScriptTag({ content: bundle.outputFiles[0].text })
  await page.waitForFunction(() => window.p)
  const offline = await page.evaluate(async () => {
    const counts = [29613, 24817]
    const ctx = new OfflineAudioContext(1, counts[0] + counts[1] + 2048, 44100)
    const left = new AlbumPcm(), right = new AlbumPcm()
    if (!await left.open(ctx, ctx.destination, location.origin + '/files/5')) throw Error('24-bit read')
    if (!await right.open(ctx, ctx.destination, location.origin + '/files/6', { startFrame: left.endFrame }))
      throw Error('32-bit read')
    const start = left.origin
    const data = (await ctx.startRendering()).getChannelData(0)
    left.release()
    right.release()
    let cursor = start, errors = 0
    for (let i = 0; i < counts.length; i++) {
      for (let j = 0; j < counts[i]; j++) {
        if (data[cursor++] !== (512 * (i + 1) + j % 127) / 32768) errors++
      }
    }
    return { frames: cursor - start, errors }
  })
  assert.deepEqual(offline, { frames: 54430, errors: 0 })
  console.log('PASS offline mono PCM 24 → 32 at 44.1 kHz', offline)
  await page.evaluate(async (script) => {
    p.setEq({ ...p.eq, limiter: false })
    p.setVolume(0)
    const ctx = engine.ctx
    const url = URL.createObjectURL(new Blob([script], { type: 'text/javascript' }))
    try { await ctx.audioWorklet.addModule(url) } finally { URL.revokeObjectURL(url) }
    window.meter = new AudioWorkletNode(ctx, 'capture', { numberOfOutputs: 0 })
    engine.spectrum.connect(meter)
  }, capture)
  await page.waitForFunction(() => p.volume === 0 && !p.eq.limiter)
  await page.evaluate(() => p.play(rows))
  await page.waitForFunction(() => p.index === 2 && !p.playing && !p.loading && engine.current.ended)
  const result = await page.evaluate(async () => {
    const channels = await new Promise(resolve => {
      meter.port.onmessage = e => resolve(e.data)
      meter.port.postMessage('read')
    })
    meter.disconnect()
    engine.spectrum.disconnect(meter)
    meter.port.close()
    const first = channels[0].findIndex(x => x > 0.001)
    const last = channels[0].findLastIndex(x => x > 0.001)
    let errors = 0, silent = 0, pos = first
    for (let i = first; i <= last; i++) if (Math.abs(channels[0][i]) < 0.001) silent++
    for (let i = 0; i < rows.length; i++) {
      for (let j = 0; j < Math.round(rows[i].seconds * engine.ctx.sampleRate); j++, pos++) {
        const value = (512 * (i + 1) + j % 127) / 32768
        if (channels[0][pos] !== value || channels[1][pos] !== -value) errors++
      }
    }
    return { frames: last - first + 1, silent, errors, history: p.history.map(t => t.id), played: p.counts.played }
  })
  console.log(result)
  assert.deepEqual(result, {
    frames: lengths.reduce((a, b) => a + b), silent: 0, errors: 0,
    history: ['local-2', 'local-1', 'local-0'], played: 3,
  })
  const playing = () => page.waitForFunction(() => p.playing && !p.loading && ready())
  const stopped = () => page.waitForFunction(() => !p.playing && !p.loading && idle())
  const album = async () => {
    await page.evaluate(() => p.play(rows))
    await playing()
  }
  await album()
  await page.evaluate(() => p.toggle())
  await stopped()
  assert(await page.evaluate(() => p.seek(0.3125) && p.playbackTime() === 0.3125))
  await page.evaluate(() => p.toggle())
  await playing()
  await page.evaluate(() => p.seek(1.0625))
  await page.waitForFunction(() => p.playbackTime() >= 1.0625 && ready())
  await page.evaluate(() => p.step())
  await playing()
  assert(await page.evaluate(() => p.index === 1 && p.playbackTime() < 0.7 && p.counts.played === 5))
  await page.evaluate(() => p.setDevice({ id: 'a', name: 'Test A' }))
  await page.waitForFunction(() => p.device?.id === 'a' && ready())
  await page.evaluate(() => p.setDevice({ id: 'b', name: 'Test B' }))
  await stopped()
  assert.equal(await page.evaluate(() => p.transportStatus.kind), 'device')
  await page.evaluate(() => p.toggle())
  await playing()
  await page.evaluate(() => p.setSleep('track'))
  await page.waitForFunction(() => p.sleep === 'track' && !ready())
  await page.evaluate(() => p.seek(p.duration))
  await stopped()
  assert(await page.evaluate(() => p.index === 1 && p.sleep == null))
  console.log('PASS pause / paused seek / resume / live seek / manual Next / device pause / sleep at end')

  await album()
  await page.evaluate(() => p.editQueue(1, null))
  await page.waitForFunction(() => p.queue.length === 2 && ready())
  assert(await page.evaluate(() => engine.tracks.some(s => s.pcm.armed && s.pcm.src.endsWith('/files/2'))))
  await page.evaluate(() => p.seek(p.duration - 0.45))
  await page.waitForFunction(() => p.index === 1 && p.playing && !p.loading)
  assert.equal(await page.evaluate(() => p.active.id), 'local-2')
  await album()
  const before = await page.evaluate(() => p.counts.played)
  await page.evaluate(() => p.disconnect())
  await stopped()
  await page.evaluate(() => p.reconnect())
  await playing()
  await page.evaluate(() => p.seek(1.5))
  await page.waitForFunction(() => p.playbackTime() >= 1.5 && ready())
  await page.evaluate(() => change({ rate: 1.25 }))
  await page.waitForFunction(() => p.playing && !p.loading && engine.current instanceof HTMLAudioElement)
  assert(await page.evaluate(() => engine.current.playbackRate === 1.25 && !ready()))
  assert(await page.evaluate(() => p.playbackTime() >= 1.5), 'A rate change near the end must not restart the file')
  assert.equal(await page.evaluate(() => p.counts.played), before)
  await page.evaluate(() => change({ rate: 1 }))
  await page.waitForFunction(() => p.rate === 1)
  await page.evaluate(() => p.play([{ ...rows[0], file: '3', id: 'local-3' }, rows[1]]))
  await page.waitForFunction(() => p.playing && !p.loading && p.active.id === 'local-3')
  assert(await page.evaluate(() => !engine.album && engine.current instanceof HTMLAudioElement))
  console.log('PASS queue replacement / reconnect and rate change preserve listen / different sample rate uses HTML')

  reads.length = 0
  await page.evaluate(() => p.play([longTrack, rows[1]]))
  await page.waitForFunction(() => ready() && engine.current.run?.nodes.size === 3)
  assert.deepEqual(reads.filter(r => r[0] === '/files/4' && r[1]).map(r => r[2]), [384000, 384000, 384000])
  await page.waitForFunction(() => engine.current.run?.offset >= 48000 * 8)
  assert(await page.evaluate(() => engine.current.run.nodes.size <= 3))
  assert(reads.every(r => r[2] <= 384000))
  const prior = await page.evaluate(() => p.counts.played)
  breakBlock = true
  await page.evaluate(() => p.play([longTrack, rows[1]]))
  await page.waitForFunction(() => p.playing && !p.loading && engine.current instanceof HTMLAudioElement)
  assert(!breakBlock)
  assert(await page.evaluate(() => p.active.id === 'local-4' && !ready()))
  assert.equal(await page.evaluate(() => p.counts.played), prior + 1)
  console.log('PASS bounded reads and replenishment / interrupted read resumes in HTML without recording twice')

  await page.evaluate(() => { holdRead(); window.pending = p.play(rows) })
  await page.waitForFunction(() => window.held && p.loading)
  await page.evaluate(() => { engine.pause(); return window.pending })
  assert(await page.evaluate(() => idle()), 'A profile pause during the first range request must not start HTML playback')
  await album()
  await page.evaluate(() => p.toggle())
  await stopped()
  await page.evaluate(() => { holdRead(); window.pending = p.toggle() })
  await page.waitForFunction(() => window.held && p.loading)
  await page.evaluate(() => { engine.pause(); return window.pending })
  assert(await page.evaluate(() => idle()), 'A profile pause while resuming must not restart playback')
  await album()
  await page.evaluate(() => root.unmount())
  await page.waitForFunction(() => idle() && engine.ctx.state === 'suspended')
  assert(await page.evaluate(() => engine.tracks.every(s => !s.pcm.src && !s.audio.hasAttribute('src'))))
  console.log('PASS profile release cancels both the active slot and the scheduled successor')
  assert.deepEqual(errors, [])
} finally {
  await browser.close()
}
