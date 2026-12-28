// Default: Windows QA VM, disposable profile, synthetic metadata. TEST_EXE
// selects the build. --headless-fixture: no Windows host or system controls,
// just the bundled UI, a fake Media Session and a muted in-memory WAV.
import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { promisify } from 'node:util'
import { silence } from '../cloud/test-helpers.mjs'

// Windows PowerShell 5.1 has the WinRT projection. Read the same fields as a
// system widget, without opening Smooth or issuing media commands.
// Only inspect the synthetic track on a disposable desktop. Never log metadata.
const readSession = `
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$task = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
  $_.Name -eq 'AsTask' -and $_.GetParameters().Length -eq 1 -and
  $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation\`1'
} | Select-Object -First 1
function Read-MediaResult($request, [type]$kind) {
  $pending = $task.MakeGenericMethod($kind).Invoke($null, @($request))
  if (!$pending.Wait(2500)) { throw 'WinRT timeout' }
  $pending.GetAwaiter().GetResult()
}
$managerType = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager, Windows.Media.Control, ContentType=WindowsRuntime]
$mediaType = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties, Windows.Media.Control, ContentType=WindowsRuntime]
$streamType = [Windows.Storage.Streams.IRandomAccessStreamWithContentType, Windows.Storage.Streams, ContentType=WindowsRuntime]
$manager = Read-MediaResult ($managerType::RequestAsync()) $managerType
$deadline = [DateTime]::UtcNow.AddSeconds(4)
if ($env:LUMA_QA_STATUS -eq 'Idle') {
  if (@($manager.GetSessions()).Count) { 'busy' } else { 'idle' }
  exit 0
}
$found = $false
do {
  $sessions = @($manager.GetSessions())
  if ($sessions.Count -gt 1) { 'duplicate'; exit 0 }
  foreach ($session in $sessions) {
    $found = $true
    $app = $session.SourceAppUserModelId
    if ($app -notmatch 'noctlume|luma|nosociety' -or $app -match 'webview') { 'unexpected'; exit 0 }
    $current = $manager.GetCurrentSession()
    if (!$current -or $current.SourceAppUserModelId -cne $app) { continue }
    $media = Read-MediaResult ($session.TryGetMediaPropertiesAsync()) $mediaType
    if ($media.Title -cne $env:LUMA_QA_TITLE -or $media.Artist -cne $env:LUMA_QA_ARTIST -or
        $media.AlbumTitle -cne 'Local' -or !$media.Thumbnail) { continue }
    if ($session.GetPlaybackInfo().PlaybackStatus.ToString() -cne $env:LUMA_QA_STATUS) { continue }
    $image = Read-MediaResult ($media.Thumbnail.OpenReadAsync()) $streamType
    # Windows PowerShell projects this interface as __ComObject. Bind the
    # one-argument overload explicitly to obtain an owned .NET stream.
    $asStream = [System.IO.WindowsRuntimeStreamExtensions].GetMethods() | Where-Object {
      $_.Name -eq 'AsStreamForRead' -and $_.GetParameters().Length -eq 1
    } | Select-Object -First 1
    $stream = $asStream.Invoke($null, @($image))
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
      if ($stream.Length -lt 1 -or $stream.Length -gt 1048576) { throw 'Invalid thumbnail size' }
      [Convert]::ToBase64String($sha.ComputeHash($stream))
    } finally { $sha.Dispose(); $stream.Dispose() }
    exit 0
  }
  Start-Sleep -Milliseconds 125
} while ([DateTime]::UtcNow -lt $deadline)
if (!$found) { 'absent'; exit 0 }
throw 'The fixture title, artist, album, status or cover did not reach Windows'
`

async function observe(title, artist, status) {
  const { stdout } = await promisify(execFile)('powershell.exe', [
    '-NoProfile', '-NonInteractive', '-EncodedCommand', Buffer.from(readSession, 'utf16le').toString('base64'),
  ], {
    windowsHide: true, timeout: 15000,
    env: { ...process.env, LUMA_QA_TITLE: title, LUMA_QA_ARTIST: artist, LUMA_QA_STATUS: status },
  })
  return stdout.trim()
}

async function exerciseNative(page) {
  await page.locator('.shell').waitFor()
  const title = 'Fixture ' + randomUUID()
  const required = process.env.TEST_REQUIRE_SMTC === '1'
  const canRead = required ||
    (process.env.GITHUB_ACTIONS === 'true' && process.env.RUNNER_ENVIRONMENT === 'github-hosted')
  // Hosted VMs start clean and may lack the WinRT API entirely. Only attempt
  // their first WinRT read after the native host reports a working transport.
  if (required) assert.equal(await observe('', '', 'Idle'), 'idle', 'Run the media probe on a desktop without other media sessions')
  if (!canRead) console.log('SKIP Windows session readback and duplicate detection. Set TEST_REQUIRE_SMTC=1 on an isolated desktop.')
  const lines = ['Строка 1', 'Строка 2']
  let baseline
  if (canRead) await page.exposeFunction('checkFixtureSession', async stage => {
    assert.ok([0, 1, 2, 3].includes(stage))
    const cover = await observe(title, lines[stage - 1] ?? 'Synthetic', stage === 3 ? 'Paused' : 'Playing')
    if (stage === 0 && cover === 'absent' && !required) {
      console.log('SKIP Windows did not expose a global media session on this runner')
      return
    }
    assert.notEqual(cover, 'duplicate', 'Multiple Windows media sessions during Luma playback')
    assert.notEqual(cover, 'unexpected', 'The system player must be native Luma, not WebView2')
    assert.match(cover, /^[A-Za-z0-9+/]{43}=$/, 'Expected a current Windows session with a 256 × 256 test cover')
    if (stage === 0) baseline = cover
    assert.equal(cover, baseline, 'Changing the current line or pausing must retain the thumbnail')
    if (stage === 3) console.log('PASS Single current Luma session during HTML audio playback, both lines, stable title and cover, and restored artist on pause')
    return true
  })
  // Pass only the header across CDP and allocate the silent PCM in the page.
  const pcmBytes = 30 * 88200
  const header = [...silence(pcmBytes + 44).subarray(0, 44)]
  return page.evaluate(async ({ title, lines, canRead, header, pcmBytes }) => {
    const { call } = window.music
    const { epoch } = await call('profileInfo')
    if (!Number.isSafeInteger(epoch) || epoch < 1) throw Error('Missing test profile generation')
    const tile = document.createElement('canvas')
    tile.width = tile.height = 256
    const ctx = tile.getContext('2d')
    ctx.fillStyle = '#ddd'
    ctx.fillRect(0, 0, 256, 256)
    const png = tile.toDataURL('image/png').split(',')[1]
    let revision = 40000
    const update = (patch = {}) => call('mediaSync', {
      epoch, revision: ++revision, serial: 40000, en: false, private: false,
      title, artist: 'Synthetic', album: 'Local', rate: 1, duration: 30,
      position: 2, status: 'playing', canPlay: false, canPause: true,
      canPrevious: true, canNext: true, canSeek: true, ...patch,
    })
    const art = (data = png) => call('mediaArt', { epoch, serial: 40000, png: data })
    const result = {}
    let audio
    try {
      result.first = await update()
      // Explorer can create a taskbar button after the WebView has loaded.
      for (let i = 0; i < 4 && !result.first?.thumbbar; i++) {
        await new Promise(resolve => setTimeout(resolve, 250))
        result.first = await update()
      }
      result.malformed = await art('AAAA')
      result.cover = await art()
      const readBack = canRead && result.first?.smtc && result.cover && await window.checkFixtureSession(0)
      if (readBack) {
        // A metadata-only IPC test cannot trigger the competing WebView2 player.
        const wav = new Blob([Uint8Array.from(header), new Uint8Array(pcmBytes)], { type: 'audio/wav' })
        audio = new Audio(URL.createObjectURL(wav))
        await new Promise((resolve, reject) => {
          const timer = setTimeout(() => reject(Error('Silent HTML audio did not start')), 8000)
          audio.ontimeupdate = () => {
            if (audio.currentTime >= 1) {
              clearTimeout(timer)
              audio.ontimeupdate = null
              resolve()
            }
          }
          audio.play().catch(error => { clearTimeout(timer); reject(error) })
        })
      }
      result.line = await update({ line: lines[0], position: 3 })
      if (readBack) await window.checkFixtureSession(1)
      result.nextLine = await update({ line: lines[1], position: 5 })
      if (readBack) await window.checkFixtureSession(2)
      if (audio) {
        if (audio.paused || audio.currentTime <= 0) throw Error('Silent HTML audio did not advance')
        audio.pause()
      }
      result.pause = await update({
        line: lines[1], // A late line must not remain visible after pause.
        status: 'paused', canPlay: true, canPause: false, canNext: false, canSeek: false, position: 7,
      })
      if (readBack) await window.checkFixtureSession(3)
      result.seek = await update({ position: 17, rate: 1.25, canNext: false })
      result.staleRevision = await update({ revision: 1 })
      result.oldProfile = await update({ epoch: epoch + 1 })
      result.private = await update({ serial: 40001, private: true, en: true })
      result.staleArt = await art()
    } finally {
      if (audio) {
        audio.pause()
        URL.revokeObjectURL(audio.src)
      }
      result.stop = await update({
        serial: 40002, status: 'stopped', private: true, canPlay: false,
        canPause: false, canSeek: false, canNext: false, canPrevious: false,
      })
    }
    return result
  }, { title, lines, canRead, header, pcmBytes })
}

// After exercising real IPC, make the native transport unavailable on purpose.
// Keep WebView2's own Media Session API and the bundled app code intact. The
// synthetic, paused queue is in memory only, and never opens an audio device.
function installFallbackFixture() {
  if (window !== window.top) return
  const hidden = sessionStorage.getItem('test-private-session') === '1'
  const probe = window.mediaProbe = { openedAudio: false }
  // Some Windows Server WebViews expose a MediaSession object with read-only
  // bindings. Probe a neutral value before app initialization, then clear it.
  // A writable implementation must still pass every check against the app.
  try {
    const session = navigator.mediaSession
    if (typeof session?.setActionHandler === 'function' && typeof MediaMetadata === 'function') {
      try {
        session.metadata = new MediaMetadata({ title: 'Luma' })
        session.playbackState = 'paused'
        probe.writable = session.metadata?.title === 'Luma' && session.playbackState === 'paused'
      } finally {
        session.metadata = null
        session.playbackState = 'none'
      }
    }
  } catch { probe.writable = false }
  const track = {
    id: 'local-qa', file: 'qa', title: 'Synthetic session', titleFromFile: false,
    artist: 'Fixture', album: 'Local', seconds: 30, pinned: true,
  }
  const queue = [track]
  if (sessionStorage.getItem('test-media-next') === '1')
    queue.push({ ...track, id: 'local-next', file: 'next', title: 'Continuation' })
  let bridge
  Object.defineProperty(window, 'music', {
    configurable: true, get: () => bridge,
    set(api) {
      bridge = {
        ...api,
        async call(name, ...args) {
          if (name === 'mediaSync') {
            probe.update = args[0]
            if (hidden) throw Error('Simulated unavailable transport')
            if (probe.simulateActive) return { smtc: true, active: true, thumbbar: false }
            return { smtc: false, active: false, thumbbar: false }
          }
          if (name === 'storageRead') {
            const state = await api.call(name, ...args)
            return {
              ...state, volume: 0, queue, position: 0, resume: null,
              settings: {
                ...state.settings, privateMode: hidden, updates: false, sounds: false, autoplay: false,
                gapless: false, resume: false, tray: false, motion: false,
              },
            }
          }
          if (name === 'storageWrite' || name === 'trayUpdate') return
          if (name === 'chart') return []
          if (probe.silentWave && name === 'fileUrl') return probe.silentWave
          if (['stream', 'directStart', 'fileUrl', 'mediaArt'].includes(name)) {
            probe.openedAudio = true
            throw Error('Media access disabled in this fixture')
          }
          return api.call(name, ...args)
        },
      }
    },
  })
}

async function checkFallback(page, hidden) {
  await page.evaluate(value => sessionStorage.setItem('test-private-session', value), hidden ? '1' : '0')
  await page.reload()
  const play = page.locator('footer .mainPlay')
  await play.waitFor()
  assert.ok(await play.isEnabled(), 'In-app controls must remain available without a media session')
  const title = hidden ? 'Luma' : 'Synthetic session'
  await page.waitForFunction(expected => window.mediaProbe?.update?.title === expected, title)
  const available = await page.evaluate(() => window.mediaProbe.writable === true)
  if (available)
    await page.waitForFunction(expected => navigator.mediaSession.metadata?.title === expected, title)
  const checks = await page.evaluate(available => {
    const { openedAudio, update } = window.mediaProbe
    const session = available ? navigator.mediaSession : null
    return {
      openedAudio, status: update.status, hidden: update.private,
      canPlay: update.canPlay, canSeek: update.canSeek, canNext: update.canNext,
      nativeRedacted: !update.artist && !update.album && !update.cover,
      browserRedacted: !session?.metadata?.artist && !session?.metadata?.album && !session?.metadata?.artwork?.length,
      playback: session?.playbackState,
    }
  }, available)
  assert.equal(checks.openedAudio, false)
  assert.equal(checks.status, 'paused')
  assert.equal(checks.canPlay, true)
  assert.equal(checks.canNext, false)
  assert.equal(checks.canSeek, false, 'A restored duration cannot make an unopened stream seekable')
  assert.equal(checks.hidden, hidden)
  if (hidden) assert.ok(checks.nativeRedacted && checks.browserRedacted)
  if (available) assert.equal(checks.playback, 'paused')
  return available
}

function nativeReport(result) {
  assert.equal(result.malformed, false, 'The host must reject an invalid PNG')
  assert.equal(result.staleRevision, null, 'The host must ignore a late revision')
  assert.equal(result.oldProfile, null, 'Only the open profile may update the session')
  assert.ok(result.staleArt === false || result.staleArt === null, 'A stale cover was accepted')
  const steps = [result.first, result.line, result.nextLine, result.pause, result.seek, result.private, result.stop]
  for (const step of steps) {
    assert.ok(step && ['smtc', 'active', 'thumbbar'].every(field => typeof step[field] === 'boolean'),
      'Expected host capability flags for every valid mediaSync request')
    if (!step.smtc) assert.equal(step.active, false)
  }
  const smtc = result.first.smtc
  // Explorer is optional on Server. A late registration or a single successful
  // registration before a disconnected shell is not evidence of working updates.
  const taskbar = steps.every(step => step.thumbbar)
  if (smtc) {
    for (const step of steps.slice(0, -1)) {
      assert.equal(step.smtc, true)
      assert.equal(step.active, true)
    }
    assert.equal(result.cover, true, 'An active session must accept the 256 × 256 test image')
    assert.equal(result.stop.active, false)
  } else {
    assert.equal(result.cover, false)
  }
  return { smtc, taskbar }
}

async function checkHost(page) {
  const { smtc, taskbar } = nativeReport(await exerciseNative(page))
  console.log(smtc
    ? 'PASS native SMTC accepted playback, thumbnail, pause, position, privacy and shutdown updates'
    : 'SKIP native SMTC unavailable on this Windows desktop')
  console.log(taskbar
    ? 'PASS Explorer accepted three-button toolbar registration and updates. Appearance and physical clicks not tested.'
    : 'SKIP Explorer toolbar was unavailable during one or more updates')
  await page.addInitScript(installFallbackFixture)
  const browser = await checkFallback(page, false)
  const privateBrowser = await checkFallback(page, true)
  if (browser && privateBrowser) console.log('PASS forced WebView2 fallback, paused metadata and private redaction')
  else console.log('SKIP browser Media Session unavailable. PASS player controls remain visible without system controls.')
  // An interactive release VM can require capabilities that headless CI lacks.
  if (process.env.TEST_REQUIRE_SMTC === '1') assert.ok(smtc, 'SMTC required by this QA target')
  if (process.env.TEST_REQUIRE_THUMBBAR === '1') assert.ok(taskbar, 'Explorer toolbar required by this QA target')
}

function installHeadlessHost() {
  const session = {
    handlers: {},
    setActionHandler(action, handler) { this.handlers[action] = handler },
    setPositionState(state) { this.position = state },
  }
  const support = sessionStorage.getItem('test-media-support')
  if (support === 'blocked') {
    for (const name of ['metadata', 'playbackState'])
      Object.defineProperty(session, name, { set() { throw Error('Read-only test session') } })
  }
  Object.defineProperty(navigator, 'mediaSession', {
    get() {
      if (support === 'denied') throw Error('Media session access denied')
      return support === 'missing' ? undefined : session
    },
  })
  Object.defineProperty(navigator, 'mediaDevices', { value: new EventTarget() })
  window.MediaMetadata = class { constructor(properties) { Object.assign(this, properties) } }
  window.__TAURI__ = {
    event: { listen(_, callback) {
      window.sendMockCommand = data => callback({ payload: { event: 'media-control', data } })
    } },
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false }) },
    core: { async invoke(_, { name }) {
      if (name === 'init') return location.origin + '/'
      if (name === 'profileOpen')
        return { epoch: 1, name: 'Test', unowned: [], groups: {}, shared: [], people: [] }
      if (name === 'storageRead') return {}
      if (name === 'versions') return { tracks: {}, albums: {}, count: 0 }
      if (name === 'device') return { id: 'mock', name: 'Fixture' }
      return null
    } },
  }
}

async function checkHeadless() {
  const { chromium } = await import('playwright-core')
  const { origin, serve } = await import('./web-audio-fixture.mjs')
  const server = { smtc: false, active: false, thumbbar: false }
  const result = {
    first: server, line: server, nextLine: server, pause: server, seek: server, private: server, stop: server, malformed: false,
    staleRevision: null, oldProfile: null, cover: false, staleArt: false,
  }
  assert.deepEqual(nativeReport(result), { smtc: false, taskbar: false })
  assert.equal(nativeReport({ ...result, stop: { ...server, thumbbar: true } }).taskbar, false)
  assert.throws(() => nativeReport({ ...result, pause: null }), /capability flags/)
  const active = { ...server, smtc: true, active: true }
  const all = { ...result, first: active, line: active, nextLine: active, pause: active, seek: active, private: active,
    stop: { ...active, active: false }, cover: true }
  assert.deepEqual(nativeReport(all), { smtc: true, taskbar: false })
  assert.throws(() => nativeReport({ ...all, nextLine: server }))
  assert.throws(() => nativeReport({ ...all, cover: false }), /must accept/)
  const ready = { ...active, thumbbar: true }
  const interactive = { ...all, first: ready, line: ready, nextLine: ready, pause: ready, seek: ready, private: ready,
    stop: { ...ready, active: false } }
  assert.deepEqual(nativeReport(interactive), { smtc: true, taskbar: true })
  assert.equal(nativeReport({ ...interactive, pause: active }).taskbar, false)
  const browser = await chromium.launch({
    ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
    headless: true,
    args: ['--mute-audio', '--disable-background-networking', '--autoplay-policy=no-user-gesture-required',
      '--disable-features=HardwareMediaKeyHandling,GlobalMediaControls'],
  })
  try {
    const page = await browser.newPage({ serviceWorkers: 'block' })
    page.setDefaultTimeout(9000)
    const errors = []
    page.on('pageerror', e => errors.push(e.message))
    await page.route('**/*', serve)
    await page.routeWebSocket('**/*', ws => ws.close())
    // Playwright does not guarantee the order of multiple init scripts. The
    // probe must only ever access our mock in this headless scenario.
    await page.addInitScript({ content: `(${installHeadlessHost})(); (${installFallbackFixture})();` })
    await page.goto(origin)
    assert.ok(await checkFallback(page, false))
    assert.ok(await checkFallback(page, true))
    for (const mode of ['blocked', 'missing', 'denied']) {
      await page.evaluate(value => sessionStorage.setItem('test-media-support', value), mode)
      assert.equal(await checkFallback(page, false), false)
    }
    await page.evaluate(() => {
      sessionStorage.removeItem('test-private-session')
      sessionStorage.removeItem('test-media-support')
      sessionStorage.setItem('test-media-next', '1')
    })
    await page.reload()
    await page.waitForFunction(() => !!navigator.mediaSession.handlers.play)
    await page.evaluate(() => {
      const { handlers } = navigator.mediaSession
      if (!handlers.nexttrack || handlers.seekto) throw Error('Wrong restored queue controls')
      window.mediaProbe.silentWave = location.origin + '/fixture.wav'
      handlers.play()
    })
    await page.waitForFunction(() => navigator.mediaSession.playbackState === 'playing' &&
      navigator.mediaSession.position?.duration === 33 && !!navigator.mediaSession.handlers.seekto)
    await page.evaluate(() => {
      window.oldSeek = navigator.mediaSession.handlers.seekto
      window.oldSeek({ seekTime: 9 })
    })
    await page.waitForFunction(() => window.mediaProbe.update.position >= 9)
    await page.evaluate(() => navigator.mediaSession.handlers.nexttrack())
    await page.waitForFunction(() => navigator.mediaSession.metadata?.title === 'Continuation' &&
      navigator.mediaSession.playbackState === 'playing')
    await page.evaluate(() => {
      const { handlers } = navigator.mediaSession
      if (handlers.nexttrack || !handlers.seekto) throw Error('Wrong last-track controls')
      if (window.oldSeek({ seekTime: 27 })) throw Error('Delayed browser action was accepted')
      window.mediaProbe.simulateActive = true
      handlers.pause()
    })
    await page.waitForFunction(() => window.mediaProbe.update.status === 'paused' &&
      navigator.mediaSession.playbackState === 'none')
    await page.evaluate(() => {
      const { epoch, serial, canNext, canSeek, position } = window.mediaProbe.update
      if (canNext || !canSeek || position > 5) throw Error('Incorrect handover')
      window.sendMockCommand({ epoch, serial, action: 'seek', position: 11, sequence: 1 })
    })
    await page.waitForFunction(() => window.mediaProbe.update.position === 11)
    assert.deepEqual(errors, [])
    console.log('PASS headless synthetic Web Audio, simulated browser and native controls, privacy and optional Explorer flags')
  } finally { await browser.close() }
}

if (process.argv[2] === '--headless-fixture') await checkHeadless()
else {
  assert.equal(process.argv.length, 2, 'Expected no arguments on a QA VM or --headless-fixture')
  const { launch } = await import('./host-test.mjs')
  await launch(checkHost, {
    profile: 'windows-media-' + randomUUID(),
    exe: process.env.TEST_EXE,
    fixed: !!process.env.TEST_FIXED,
  })
}
