// Real React player + muted Web Audio. All bridge calls and HTTP responses
// use synthetic data. No user profile, listening port or live audio device.
import assert from 'node:assert/strict'
import { mkdir } from 'node:fs/promises'
import { resolve } from 'node:path'
import { build } from 'esbuild'
import { chromium } from 'playwright-core'
import { origin, serve } from './web-audio-fixture.mjs'

function installBridge() {
  const song = (id) => ({ id: String(id), artist: 'Fixture', title: 'Row ' + id, seconds: 33 })
  const duplicate = song(1)
  const f = (window.fixture = {
    song,
    state: { queue: [duplicate, song(2), duplicate, song(3)], position: 2, volume: 0 },
    notes: [],
    requests: [],
    starts: 0,
    restored: 0,
    failures: {},
    uploads: [],
    stoppedUploads: [],
    releases: [],
    gate: null,
  })
  window.addEventListener('player-starting', () => f.starts++)
  window.music = {
    events: () => () => {},
    call: async (method, param) => {
      if (method === 'profileOpen') return {}
      if (method === 'storageMount') return true
      if (method === 'storageRead') return structuredClone(f.state)
      if (method === 'storageWrite') return Object.assign(f.state, structuredClone(param))
      if (method === 'cloud') {
        if (param.op === 'status') return { connected: true, deviceId: 'player', cached: [], local: [] }
        if (param.op === 'info') return { deviceId: 'player' }
        if (param.op === 'files') return { files: [] }
        if (param.op === 'state') return { data: { playlists: [], queue: [] } }
        if (param.op === 'copies') return { backups: [] }
        if (param.op === 'owned' && param.sizes) {
          if (f.holdSizes) await new Promise((resolve) => { f.releaseSizes = resolve })
          return param.keys.map((key) => ({ key, size: 64, modified: 123 }))
        }
        if (param.op === 'upload') {
          f.uploads.push(param.key)
          if (param.key === f.holdUpload)
            await new Promise((_, reject) => {
              f.abortUpload = () => {
                f.abortUpload = null
                reject(Error('Cancelled'))
              }
            })
          if (param.key === f.failUpload) throw Error('Retry fixture')
          return { id: param.digest || 'f'.repeat(64) }
        }
        if (param.op === 'cancel') {
          f.stoppedUploads.push(param.uploadKey || 'all')
          if (!param.uploadKey || param.uploadKey === f.holdUpload) f.abortUpload?.()
          return
        }
        if (param.op === 'commands') {
          if (f.holdCommands) await new Promise(resolve => { f.releaseCommands = resolve })
          return { commands: f.commands.splice(0).map(action => ({ action })) }
        }
      }
      if (method === 'copyMoment') {
        f.copied = param
        return true
      }
      if (['fileUrl', 'stream', 'similar'].includes(method)) {
        f.requests.push(param)
        if (f.gate === param) await new Promise((resolve) => f.releases.push(resolve))
        if (f.failures[param]?.length) throw Error(f.failures[param].shift())
        if (method === 'similar') return [song(99)]
        const url = location.origin + '/fixture.wav?row=' + encodeURIComponent(param)
        return method === 'fileUrl' ? url : { url, tag: 'Synthetic' }
      }
      throw Error('Unexpected bridge call ' + method)
    },
  }
  const play = HTMLMediaElement.prototype.play
  HTMLMediaElement.prototype.play = function () {
    this.muted = true
    return play.call(this)
  }
}

const scratch = resolve(import.meta.dirname, '../.cache/queue-test')
await mkdir(scratch, { recursive: true })
process.env.TMP = process.env.TEMP = scratch
const bundle = await build({
  stdin: {
    resolveDir: resolve(import.meta.dirname, '..'),
    loader: 'jsx',
    contents: `
      import { useState } from 'react'
      import { createRoot } from 'react-dom/client'
      import { usePlayer, engine } from './src/player'
      import { usePersonalCloud } from './src/CloudPanel'
      import { Inspector } from './src/Inspector'
      import { TransportStatus } from './src/TransportStatus'
      import { initialize, writer } from './src/storage.mjs'
      const f = window.fixture, root = document.getElementById('root')
      const defaults = { rate: 1, gapless: true, pauseDisconnect: true, autoplay: false }
      const resolve = t => t, notice = m => f.notes.push(m), empty = [], Cover = () => null
      const account = { uid: 'synthetic' }
      function Shell() {
        const [settings, update] = useState(defaults)
        const change = patch => update(old => ({ ...old, ...patch }))
        const p = usePlayer({ settings, chart: empty, files: empty, resolve, notice, change })
        const [sources, setSources] = useState(empty)
        const cloud = usePersonalCloud({ p, settings, files: sources, lists: empty, account, notice, change })
        const select = keys => setSources([...keys].map(file => ({
          file, title: file, digest: file === 'c' ? undefined : file.repeat(64)
        })))
        Object.assign(window, { p, engine, change, settings, cloud, sources, select })
        return <>
          <footer><TransportStatus p={p} findFile={() => f.restored++} /></footer>
          <Inspector {...{p, resolve, settings, change, Cover}} view="queue" />
        </>
      }
      window.mount = async () => {
        await writer.flush()
        window.app?.unmount()
        window.p = null
        await initialize()
        window.app = createRoot(root)
        window.app.render(<Shell/>)
      }
      mount()
    `,
  },
  bundle: true,
  write: false,
  format: 'esm',
  jsx: 'automatic',
  loader: { '.css': 'empty' },
  define: { 'process.env.NODE_ENV': '"production"' },
})
const browser = await chromium.launch({
  ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
  headless: true,
  args: ['--mute-audio', '--disable-background-networking', '--autoplay-policy=no-user-gesture-required'],
})
try {
  const page = await browser.newPage({ serviceWorkers: 'block' })
  page.setDefaultTimeout(5000)
  const errors = []
  page.on('pageerror', (e) => errors.push(e.message))
  await page.addInitScript(installBridge)
  await page.route('**/*', (route) => {
    const url = new URL(route.request().url())
    if (url.origin === origin && url.pathname === '/')
      return route.fulfill({ contentType: 'text/html', body: '<div id="root"></div>' })
    if (url.origin === origin && url.pathname === '/fixture.wav') return serve(route)
    return route.abort()
  })
  await page.goto(origin)
  await page.addScriptTag({ type: 'module', content: bundle.outputFiles[0].text })
  const run = (fn, value) => page.evaluate(fn, value)
  const until = async (fn, value) => {
    try {
      await page.waitForFunction(fn, value)
    } catch (e) {
      const trace = await run(() => ({
        requests: fixture.requests,
        notes: fixture.notes,
        index: window.p?.index,
        status: window.p?.transportStatus,
        playing: window.p?.playing,
        loading: window.p?.loading,
      }))
      throw Error(fn + ' ' + JSON.stringify({ trace, errors }), { cause: e })
    }
  }
  const playing = (slot) => until((slot) => p.index === slot && p.playing && !p.loading, slot)
  const idle = () => until(() => !p.playing && !p.loading && engine.current.paused)
  await until(() => window.p && p.index === 2)
  await until(() => cloud.info)
  // A scan completes during the size check. The new row is not implicitly
  // approved, removed entries disappear and a legacy row can still be sent.
  await run(() => {
    fixture.holdSizes = true
    select('abcd')
  })
  await until(() => sources.length === 4)
  await run(() => { void cloud.run('prepare', cloud.prepareUpload) })
  await until(() => !!fixture.releaseSizes)
  await run(() => select('cae'))
  await until(() => sources[0]?.file === 'c')
  await run(() => {
    fixture.holdSizes = false
    fixture.releaseSizes()
  })
  await until(() => !cloud.busy && cloud.uploadQueue)
  assert.deepEqual(await run(() => cloud.uploadQueue.pending.map((t) => t.key)), ['a', 'c'])
  assert.equal(await run(() => cloud.uploadQueue.bytes), 128)
  await run(() => {
    fixture.holdUpload = 'a'
    fixture.failUpload = 'c'
    void cloud.run('upload', cloud.upload)
  })
  await until(() => !!fixture.abortUpload)
  await run(() => select('ec'))
  await until(() => !cloud.busy && cloud.uploadQueue?.issues.length === 1)
  assert.deepEqual(await run(() => fixture.stoppedUploads), ['a'])
  assert.deepEqual(await run(() => fixture.uploads), ['a', 'c'])
  assert.deepEqual(await run(() => cloud.uploadQueue.issues), ['c'])
  await run(() => {
    fixture.holdUpload = 'c'
    fixture.failUpload = ''
    void cloud.run('resume', cloud.upload)
  })
  await until(() => !!fixture.abortUpload)
  await run(() => cloud.stop())
  await until(() => !cloud.busy)
  assert.deepEqual(await run(() => cloud.uploadQueue.issues), ['c'])
  await run(() => {
    fixture.holdUpload = ''
    return cloud.run('retry', (job) => cloud.upload(job, 'c'))
  })
  await until(() => !cloud.uploadQueue && !cloud.busy)
  assert.deepEqual(await run(() => fixture.uploads), ['a', 'c', 'c', 'c'])
  // Automatic runs also revalidate in-flight rows. They skip undigested
  // legacy files and continue with the rest of the original batch.
  await run(() => {
    fixture.holdUpload = 'a'
    select('abcd')
  })
  await until(() => sources.length === 4)
  await run(() => { void cloud.run('automatic', cloud.upload, true) })
  await until(() => !!fixture.abortUpload)
  await run(() => select('cde'))
  await until(() => !cloud.busy)
  assert.deepEqual(await run(() => fixture.stoppedUploads), ['a', 'all', 'a'])
  assert.deepEqual(await run(() => fixture.uploads.slice(4)), ['a', 'd'])
  await run(() => select(''))
  console.log('Cloud uploads: live revisions, targeted cancellation, legacy, failure and retry OK')
  await run(() => p.setShuffle(true))
  await until(() => p.shuffle)
  await run(() => p.toggle())
  await playing(2)
  assert.equal(await run(() => fixture.starts), 1)

  // Two rows use the same object. Dragging the active one preserves its identity.
  await page.locator('.qRow .hrow').nth(2).dragTo(page.locator('.qRow').first())
  await until(() => p.index === 0 && p.queueEntries[0] === 2)
  assert.equal(await run(() => p.playing && fixture.starts === 1), true)
  await run(() => p.undoQueue())
  await until(() => p.index === 2 && p.queueEntries[2] === 2)
  const next = await run(() => p.nextSlot)
  await run(() => p.seek(28))
  await until(() => fixture.requests.length === 2)
  assert.equal(await run(() => fixture.requests.at(-1) === p.queue[p.nextSlot].id), true)
  await run(() => p.step())
  await playing(next)
  assert.equal(await run(() => fixture.requests.length), 2)
  await run(() => p.step(-1))
  await playing(2)
  await run(() => p.toggle())
  await idle()
  await run(() => mount())
  await until(() => window.p && p.shuffle)
  assert.deepEqual(await run(() => [p.index, p.nextSlot]), [2, next])

  // Manual choices stay first, even with an inserted radio block. Cancelling
  // that block should preserve a later append and the original duplicate.
  await run(() => p.enqueueBatch([fixture.song(4), fixture.song(5)]))
  await until(() => p.queue.length === 6 && p.canUndoQueue)
  await run(() => p.enqueueBatch([fixture.song(6), fixture.song(7)], { radio: true }))
  await until(() => p.hasRadioBatch && p.queue.length === 8)
  assert.equal(await run(() => p.queue[p.nextSlot].id), '4')
  await run(() => p.enqueue(fixture.song(8)))
  await until(() => p.queue.length === 9)
  await run(() => p.returnFromRadio())
  await until(() => p.queue.length === 7 && !p.hasRadioBatch)
  assert.deepEqual(await run(() => p.queue.map((t) => t.id)), ['1', '2', '1', '4', '5', '3', '8'])
  await run(() => p.step())
  await playing(3)
  assert.equal(await run(() => p.queue[p.nextSlot].id), '5')
  await run(() => p.clearUpcoming())
  await until(() => p.nextSlot === -1)
  assert.equal(await run(() => p.active.id), '4')
  await run(() => p.undoQueue())
  await until(() => p.queue.length === 7 && p.nextSlot === 4)
  await run(() => p.setShuffle(false))
  await until(() => !p.shuffle)
  await run(() => p.previewRate(0.75))
  await until(() => p.previewActive && engine.current.playbackRate === 0.75)
  await run(() => p.step())
  await playing(4)
  assert.equal(await run(() => !p.previewActive && engine.current.playbackRate === 1), true)
  await run(() => p.seek(10))
  assert.equal(await run(() => p.copyMoment()), true)
  assert.equal(await run(() => fixture.copied), 'Fixture — Row 5 · 0:10 · https://music.yandex.ru/track/5')

  // A widget can claim playback before a delayed stream or reconnect completes.
  const starts = await run(() => fixture.starts)
  assert.equal(
    await run(() => {
      fixture.gate = '9'
      void p.play([fixture.song(9)])
      return fixture.starts
    }),
    starts + 1,
  )
  await until(() => fixture.releases.length === 1 && p.transportStatus?.kind === 'stream')
  assert.equal(await run(() => p.pauseForWidget()), true)
  await run(() => {
    fixture.gate = null
    fixture.releases.pop()()
  })
  await idle()
  await run(() => p.toggle())
  await playing(0)
  await run(() => p.disconnect())
  await until(() => p.transportStatus?.kind === 'service')
  await run(() => {
    p.pauseForWidget()
    p.reconnect()
  })
  await idle()
  assert.equal(await run(() => fixture.starts), starts + 2)

  // Device loss cancels a source load. Only the explicit resume button
  // starts playback on a replacement device.
  await run(() => p.setDevice({ id: 'one', name: 'One' }))
  await until(() => p.device?.id === 'one')
  await run(() => {
    fixture.gate = '9'
    void p.toggle()
  })
  await until(() => p.loading && fixture.releases.length === 1)
  await run(() => p.setDevice({ id: '', name: '' }))
  await until(() => p.transportStatus?.kind === 'blocked' && !p.loading)
  await run(() => {
    fixture.gate = null
    fixture.releases.pop()()
    p.setDevice({ id: 'two', name: 'Two' })
  })
  await until(() => p.transportStatus?.kind === 'device')
  await idle()
  await page.locator('footer [data-transport="device"] button').click()
  await playing(0)

  // A waiting/playing pair in one event loop must not leave a stale indicator.
  await run(() => {
    engine.current.onwaiting()
    engine.current.onplaying()
  })
  await until(() => !p.transportStatus && p.playing)
  await run(() => p.seek(13))
  await until(() => !engine.current.seeking && p.elapsed >= 13)
  const played = await run(() => p.counts.played)
  await run(() => {
    const audio = engine.current
    Object.defineProperty(audio, 'error', { configurable: true, value: { code: 2 } })
    audio.onerror()
    delete audio.error
  })
  await until(() => p.transportStatus?.kind === 'reconnecting')
  await playing(0)
  assert.equal(await run(() => p.elapsed >= 13 && p.elapsed < 15), true)
  assert.equal(await run(() => p.counts.played), played)
  await run(() => {
    fixture.failures['10'] = ['Network timeout']
    void p.play([fixture.song(10), fixture.song(11)])
  })
  await until(() => p.transportStatus?.kind === 'reconnecting')
  await run(() => p.step())
  await playing(1)
  await page.waitForTimeout(1100)
  assert.equal(await run(() => fixture.requests.filter((id) => id === '10').length), 1)
  assert.equal(await run(() => p.active.id), '11')

  // Missing file can be located. Opt-in skipping stops on the third error.
  await run(() => {
    fixture.local = { ...fixture.song(12), file: 'missing', artist: 'C:/private/file.mp3' }
    fixture.failures.missing = ['ENOENT']
    return p.play([fixture.local, fixture.song(13)])
  })
  await until(() => p.transportStatus?.kind === 'missing')
  await page.locator('footer [data-transport="missing"] button').click()
  assert.equal(await run(() => fixture.restored), 1)
  await run(() => p.copyMoment())
  assert.equal(await run(() => fixture.copied), 'Row 12 · 0:00')
  await page.locator('.queueActions summary').click()
  await page.locator('.queueActions [role="switch"]').click()
  await until(() => settings.skipUnavailable)
  await run(() => {
    fixture.failures.missing = ['ENOENT']
    return p.retryTrack()
  })
  await playing(1)
  assert.equal(await run(() => p.lastFailure?.kind), 'missing')
  await run(() => p.retryTrack())
  await playing(0)
  assert.equal(await run(() => p.lastFailure), null)
  await run(() => {
    fixture.failures.missing = Array(4).fill('ENOENT')
    return p.play([fixture.local, fixture.local, fixture.local, fixture.local])
  })
  await until(() => p.transportStatus?.kind === 'limit' && p.index === 2)
  await idle()

  // A user inserting a manual next row during an async recommendation wins.
  await run(() => change({ autoplay: true }))
  await until(() => settings.autoplay)
  await run(() => p.play([fixture.song(14)]))
  await playing(0)
  await run(() => {
    fixture.gate = '14'
    void p.step()
  })
  await until(() => p.transportStatus?.kind === 'waiting' && fixture.releases.length === 1)
  await run(() => p.enqueue(fixture.song(15), true))
  await until(() => p.nextSlot === 1)
  await run(() => {
    fixture.gate = null
    fixture.releases.pop()()
  })
  await playing(1)
  assert.equal(await run(() => p.active.id), '15')

  await run(() => change({ privateMode: true, autoplay: false }))
  await until(() => p.privateTrack)
  const before = await run(() => [fixture.state.queueOrder, fixture.state.queue, fixture.state.resume])
  await run(() => p.play([fixture.song(16)]))
  await playing(0)
  await run(() => {
    p.enqueue(fixture.song(17))
    p.seek(12)
  })
  await until(() => p.queue.length === 2)
  await run(() => p.toggle())
  await idle()
  assert.deepEqual(
    await run(() => [fixture.state.queueOrder, fixture.state.queue, fixture.state.resume]),
    before,
  )

  // The account can enter and leave private listening while a source is
  // pending. A late successful response must not start a reportable event.
  await run(() => change({ privateMode: false }))
  await until(() => !settings.privateMode)
  const priorCount = await run(() => p.journal.length)
  await run(() => {
    fixture.gate = '18'
    void p.play([fixture.song(18)])
  })
  await until(() => p.loading && fixture.releases.length === 1 && !p.privateTrack)
  await run(() => change({ privateMode: true }))
  await until(() => p.privateTrack)
  await run(() => change({ privateMode: false }))
  await until(() => !settings.privateMode)
  await run(() => {
    fixture.gate = null
    fixture.releases.pop()()
  })
  await playing(0)
  await run(() => window.dispatchEvent(new Event('checkpoint')))
  assert.equal(await run(() => p.journal.length), priorCount)
  assert.equal(await run(() => Object.values(fixture.state.listening).some(v => v.track === '18')), false)
  await run(() => p.play([fixture.song(19)]))
  await playing(0)
  assert.equal(await run(() => p.journal.length), priorCount + 1)
  assert.equal(await run(() => p.journal[0].title), 'Row 19')

  // The Wave request starts before privacy changes and resolves afterwards.
  // A stale selection must not submit an old, non-private play callback.
  await run(() => {
    const player = p, unchanged = p.watchSelection()
    fixture.finishWave = () => unchanged() && player.play([fixture.song(20)], 0, true)
    change({ privateMode: true })
  })
  await until(() => p.privateTrack)
  await run(() => fixture.finishWave())
  await run(() => change({ privateMode: false }))
  await until(() => !settings.privateMode)
  assert.deepEqual(await run(() => [p.active.id, p.privateTrack]), ['19', true])
  assert(!await run(() => fixture.requests.includes('20')))

  // A failed source can continue via an automatic skip inside the original
  // play closure. Check privacy again at the actual handover.
  await run(() => change({ skipUnavailable: true }))
  await until(() => settings.skipUnavailable)
  await run(() => {
    fixture.gate = '21'
    fixture.failures['21'] = ['404']
    void p.play([fixture.song(21), fixture.song(22)])
  })
  await until(() => p.loading && fixture.releases.length === 1 && !p.privateTrack)
  await run(() => change({ privateMode: true }))
  await until(() => p.privateTrack)
  // The list itself was chosen while public. Its checkpoint must stay at
  // the first position, even after the second track starts privately.
  await until(() => fixture.state.queue[0]?.id === '21' && fixture.state.position === 0)
  await run(() => {
    fixture.gate = null
    fixture.releases.pop()()
  })
  await playing(1)
  await run(() => change({ privateMode: false }))
  await until(() => !settings.privateMode)
  assert.deepEqual(await run(() => [p.active.id, p.privateTrack]), ['22', true])
  await run(() => window.dispatchEvent(new Event('checkpoint')))
  assert.equal(await run(() => fixture.state.position), 0)
  assert.equal(await run(() => p.journal[0].title), 'Row 19')

  // One poll may deliver several ordered commands. A pause must cancel a
  // pending Next without waiting for the second stream, even from idle.
  await run(() => p.play([fixture.song(23), fixture.song(24)]))
  await playing(0)
  await run(() => p.toggle())
  await idle()
  await run(() => {
    fixture.gate = '24'
    fixture.commands = ['next', 'pause']
    change({ personalRemote: true })
  })
  await until(() => fixture.releases.length === 1 && p.index === 1)
  await idle()
  await run(() => {
    fixture.gate = null
    fixture.releases.pop()()
    change({ personalRemote: false })
  })
  await until(() => !settings.personalRemote)
  await idle()
  assert.equal(await run(() => p.active.id), '24')
  // A poll that returns after revocation cannot start playback.
  await run(() => {
    fixture.holdCommands = true
    fixture.commands = ['previous', 'play']
    change({ personalRemote: true })
  })
  await until(() => !!fixture.releaseCommands)
  await run(() => change({ personalRemote: false }))
  await until(() => !settings.personalRemote)
  await run(() => fixture.releaseCommands())
  await until(() => fixture.commands.length === 0)
  await idle()
  assert.equal(await run(() => p.active.id), '24')

  assert.deepEqual(errors, [])
  console.log(
    'Queue in Chrome: drag, prefetch, shuffle restore, edits, widget, device, retry, skip, privacy and remote batches OK',
  )
} finally {
  await browser.close()
}
