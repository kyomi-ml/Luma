import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { build } from 'esbuild'
import { resolve } from 'node:path'
import { origin, serve } from './web-audio-fixture.mjs'
import labels from '../src/en.json' with { type: 'json' }

// No listening socket, native host or external service. Audio output remains
// muted. Inputs are generated unit impulses and a 1 kHz measurement signal.
function wave(seconds, rate) {
  const count = seconds * rate
  const bytes = Buffer.alloc(44 + count * 4)
  bytes.write('RIFF')
  bytes.writeUInt32LE(bytes.length - 8, 4)
  bytes.write('WAVEfmt ', 8)
  bytes.writeUInt32LE(16, 16)
  bytes.writeUInt16LE(1, 20)
  bytes.writeUInt16LE(2, 22)
  bytes.writeUInt32LE(rate, 24)
  bytes.writeUInt32LE(rate * 4, 28)
  bytes.writeUInt16LE(4, 32)
  bytes.writeUInt16LE(16, 34)
  bytes.write('data', 36)
  bytes.writeUInt32LE(count * 4, 40)
  for (let i = rate; i < count - rate; i++) {
    const sample = Math.round(3276 * Math.sin(2 * Math.PI * 1000 * i / rate))
    bytes.writeInt16LE(sample, 44 + 4 * i)
    bytes.writeInt16LE(-sample, 46 + 4 * i)
  }
  return bytes
}

const bytes = wave(30, 16000)
async function synthetic(route) {
  const request = route.request()
  const url = new URL(request.url())
  if (url.origin !== origin || request.method() !== 'GET') return route.abort()
  if (url.pathname === '/blank') return route.fulfill({ contentType: 'text/html', body: '<!doctype html>' })
  if (['/peq.mjs', '/soundStage.mjs', '/dsp.mjs', '/equalizerGrid.mjs', '/sleepFade.mjs'].includes(url.pathname))
    return route.fulfill({ path: resolve(import.meta.dirname, '../src/' + url.pathname.slice(1)), contentType: 'text/javascript' })
  if (url.pathname !== '/files/local') return serve(route)
  const range = /^bytes=(\d+)-(\d*)$/.exec(request.headers().range)
  const from = range ? Number(range[1]) : 0
  const end = range?.[2] ? Math.min(Number(range[2]), bytes.length - 1) : bytes.length - 1
  const headers = { 'accept-ranges': 'bytes', 'content-length': String(end - from + 1) }
  if (range) headers['content-range'] = 'bytes ' + from + '-' + end + '/' + bytes.length
  return route.fulfill({
    status: range ? 206 : 200,
    contentType: 'audio/wav',
    body: bytes.subarray(from, end + 1),
    headers,
  })
}

function bridge() {
  const language = location.search.slice(1)
  const file = {
    id: 'local-local', file: 'local', digest: 'c'.repeat(64), seconds: 30, format: 'WAV',
    album: 'Audio Test', title: 'Synthetic', artist: 'Fixture',
  }
  const state = window.fixtureState = JSON.parse(sessionStorage.getItem('audio-' + language) || 'null') || {
    volume: 0.21, files: [file], queue: [file], position: 0,
    settings: { language, sounds: false, updates: false, originals: false, autoplay: false, motion: false },
  }
  if (language === 'decoder' || language === 'private') {
    // Exercise the non-range path with a supported synthetic file and
    // alternate library metadata. No external decoder dependency is needed.
    file.format = 'Audio'
    state.settings.normalize = true
    state.settings.replayGain = 'lufs'
    state.settings.privateMode = language === 'private'
  }
  window.clips = []
  window.__TAURI__ = {
    window: { getCurrentWindow: () => ({ isFullscreen: async () => false, startDragging() {} }) },
    event: { listen() {} },
    core: {
      async invoke(method, { name, args }) {
        switch (name) {
          case 'init': return location.origin + '/'
          case 'profileOpen': return { epoch: 14, name: 'Test', unowned: [], groups: {}, shared: [], people: [] }
          case 'storageRead': return structuredClone(state)
          case 'storageWrite':
            Object.assign(state, args[0].value)
            sessionStorage.setItem('audio-' + language, JSON.stringify(state))
            return
          case 'chart': return []
          case 'versions': return { tracks: {}, albums: {}, count: 0 }
          case 'device': return { id: 'mock', name: 'Synthetic stereo' }
          case 'cloud': return { connected: false, local: [], cached: [] }
          case 'exclusive': return null
          case 'exportClip':
            window.clips.push(args[0])
            return { duration: args[0].value.end - args[0].value.start }
          default: return null
        }
      },
    },
  }
}

async function offline(page) {
  await page.goto(origin + '/blank')
  const result = await page.evaluate(async () => {
    const { soundStage } = await import('/soundStage.mjs')
    const { eqPlan, crossfade } = await import('/dsp.mjs')
    const { equalizerStage } = await import('/peq.mjs')
    const { chooseGrid } = await import('/equalizerGrid.mjs')
    const { scheduleSleep } = await import('/sleepFade.mjs')
    const rate = 48000
    const base = { bands: 12, auto: false, preamp: 0, gains: Array(12).fill(1), effect: 'Без эффекта' }
    async function render(eq, mono = false) {
      const ctx = new OfflineAudioContext(2, 4800, rate)
      const buffer = ctx.createBuffer(mono ? 1 : 2, 4800, rate)
      buffer.getChannelData(0)[0] = 0.5
      const source = ctx.createBufferSource()
      source.buffer = buffer
      soundStage(ctx, source, eq).output.connect(ctx.destination)
      source.start()
      const audio = await ctx.startRendering()
      return [0, 1].map((ch) => {
        const data = audio.getChannelData(ch)
        return [data[0], data.slice(1).reduce((sum, v) => sum + v * v, 0)]
      })
    }
    const checks = {
      mono: await render({ mono: true }),
      toRight: await render({ balance: 1 }, true),
      wet: await render({ effect: 'Реверберация', wet: 1 }),
      dry: await render({ effect: 'Реверберация', wet: 0 }),
      lofi: await render({ effect: 'Lo-Fi', lofi: 1 }),
      clean: await render({ effect: 'Lo-Fi', lofi: 0 }),
      treble: await render({ effect: 'Высокие частоты', treble: 6 }),
    }
    const ctx = new OfflineAudioContext(1, rate, rate)
    const source = ctx.createConstantSource()
    const gain = ctx.createGain()
    source.connect(gain).connect(ctx.destination)
    source.start()
    scheduleSleep(gain.gain, 0, { delay: 0.2, seconds: 0.6 })
    const restoring = ctx.suspend(0.5).then(() => {
      scheduleSleep(gain.gain, ctx.currentTime, null)
      return ctx.resume()
    })
    const curve = (await ctx.startRendering()).getChannelData(0)
    await restoring
    checks.sleep = [curve[0], curve[rate * 0.5], curve[rate * 0.6], curve[rate * 0.75]]
    for (const [mode, power] of [['linear', false], ['equalPower', true]]) {
      const ctx = new OfflineAudioContext(2, rate, rate)
      const merge = ctx.createChannelMerger(2)
      merge.connect(ctx.destination)
      const gains = [0, 1].map((channel) => {
        const source = ctx.createConstantSource()
        const gain = ctx.createGain()
        source.connect(gain).connect(merge, 0, channel)
        source.start()
        return gain.gain
      })
      crossfade(gains[0], gains[1], 0, 1, power)
      const changing = ctx.suspend(0.75).then(() => {
        crossfade(gains[1], gains[0], ctx.currentTime, 0.24, power)
        return ctx.resume()
      })
      const rendered = await ctx.startRendering()
      await changing
      checks[mode] = [0, 1].map((i) => {
        const pcm = rendered.getChannelData(i)
        return [pcm[rate / 2], pcm[Math.round(rate * 0.75)], pcm[Math.round(rate * 0.76)], pcm.at(-1)]
      })
    }
    const times = {}
    for (const size of [6, 12, 31, 31, 12, 6, 6, 12, 31]) {
      const eq = { ...base, ...chooseGrid(base, size) }
      const ctx = new OfflineAudioContext(2, rate * 2, rate)
      const signal = ctx.createBufferSource()
      signal.buffer = ctx.createBuffer(2, 2 * rate, rate)
      signal.buffer.getChannelData(0).fill(0.1)
      signal.buffer.getChannelData(1).fill(-0.2)
      const stage = equalizerStage(ctx, signal, eq, eqPlan(eq, rate))
      stage.output.connect(ctx.destination)
      signal.start()
      const then = performance.now()
      const rendered = await ctx.startRendering()
      const cost = (performance.now() - then) / 2
      if (!Number.isFinite(rendered.getChannelData(0)[rate])) throw Error('Invalid EQ render')
      ;(times[size] ??= []).push(cost)
    }
    return { checks, times }
  })
  const { checks, times } = result
  assert.deepEqual(checks.mono, [[0.25, 0], [0.25, 0]])
  assert.deepEqual(checks.toRight, [[0, 0], [0.5, 0]])
  assert(checks.wet[0][1] > 0 && checks.dry[0][1] === 0)
  assert(checks.lofi[0][1] > 0 && checks.clean[0][1] === 0)
  assert(checks.treble[0][0] > 0.5)
  for (const [mode, target] of [['linear', 0.5], ['equalPower', Math.SQRT1_2]]) {
    const [left, right] = checks[mode]
    assert(Math.abs(left[0] - target) < 0.001 && Math.abs(right[0] - target) < 0.001)
    assert(Math.abs(right[1] - right[2]) < 0.05, JSON.stringify(checks[mode]))
    assert(Math.abs(left[3] - 1) < 0.001 && Math.abs(right[3]) < 0.001)
  }
  assert(checks.sleep[0] === 1 && Math.abs(checks.sleep[1] - 0.5) < 0.02 &&
    checks.sleep[2] > 0.7 && checks.sleep[2] < 0.95 && checks.sleep[3] === 1, JSON.stringify(checks.sleep))
  console.log('PASS offline stereo, room send, Lo-Fi, treble and cancellable sleep')
  console.log('EQ render, median ms per second, stereo 48 kHz',
    Object.fromEntries(Object.entries(times).map(([k, v]) => [k, +v.sort((a, b) => a - b)[1].toFixed(2)])))
}

async function slotHandover(page) {
  const bundle = await build({
    entryPoints: [resolve(import.meta.dirname, '../src/audio.js')],
    bundle: true, write: false, format: 'esm', platform: 'browser',
  })
  await page.route(origin + '/transport.mjs', route => route.fulfill({
    contentType: 'text/javascript', body: bundle.outputFiles[0].text,
  }))
  const result = await page.evaluate(async () => {
    const { audioEngine, defaultEQ } = await import('/transport.mjs')
    const engine = audioEngine()
    engine.volume(0)
    const a = location.origin + '/fixture.wav?a', b = location.origin + '/fixture.wav?b'
    await engine.load(a, 0, 1, false, false, null, null, 21)
    const resumed = engine.current.currentTime
    await engine.load(b, 2, 1)
    engine.pause()
    await engine.load(a, 0, 1)
    const fresh = engine.current.currentTime
    engine.prepare(b)
    const source = engine.current
    const abort = new AbortController()
    abort.abort()
    const cancelled = await engine.load(b, 0, 1, false, false, null, abort.signal)
      .then(() => false, () => engine.current === source)
    await engine.load(b, 0, 1)
    const prepared = engine.current.currentTime
    const joins = new Set()
    const connect = AudioNode.prototype.connect
    const detach = AudioNode.prototype.disconnect
    try {
      AudioNode.prototype.connect = function (target, ...args) {
        if (target === engine.spectrum) joins.add(this)
        return connect.call(this, target, ...args)
      }
      AudioNode.prototype.disconnect = function (...args) {
        if (!args.length || args[0] === engine.spectrum) joins.delete(this)
        return detach.apply(this, args)
      }
      for (const effect of ['Реверберация', 'Хорус', 'Эхо', 'Lo-Fi', 'Без эффекта'])
        engine.configure({ ...defaultEQ, effect })
    } finally {
      AudioNode.prototype.connect = connect
      AudioNode.prototype.disconnect = detach
      engine.prepare(a)
      engine.release()
      await engine.ctx.close()
    }
    const cleared = engine.tracks.every(slot => slot.audio.paused && !slot.audio.hasAttribute('src'))
    return { resumed, fresh, cancelled, prepared, joins: joins.size, cleared }
  })
  assert.ok(result.resumed >= 21)
  assert.ok(result.fresh < 1, 'A paused outgoing crossfade slot must not be mistaken for a fresh preload')
  assert.ok(result.cancelled)
  assert.ok(result.prepared < 1)
  assert.equal(result.joins, 1, 'only the active effects chain reaches the playback bus')
  assert.ok(result.cleared)
  console.log('PASS pause / reverse during crossfade, preloads, abort and effects cleanup')
}

async function controls(page, lang) {
  const en = lang === 'en'
  const t = (ru, english) => en ? english ?? labels[ru] : ru
  const body = page.locator('.prefBody')
  const button = (parent, name) => parent.getByRole('button', { name, exact: true })
  const nav = (ru) => button(page.locator('.prefsNav nav'), t(ru)).click()
  const saved = (check) => page.waitForFunction(check)
  async function settings() {
    await page.goto(origin + '/?' + lang)
    await page.locator('.homeView').waitFor()
    await button(page.locator('aside'), t('Настройки')).click()
    await nav('Эквалайзер')
  }
  await settings()
  const bands = body.getByRole('combobox', { name: t('Полосы'), exact: true })
  for (const size of [6, 10, 15, 31]) {
    await bands.selectOption(String(size))
    await page.locator('.soundBands[data-count="' + size + '"]').waitFor()
    assert.equal(await page.locator('.soundBands input').count(), size)
  }
  await page.locator('.soundBands input').nth(3).press('ArrowUp')
  await saved(() => window.fixtureState.eq?.grids?.[31]?.[3] === 1)
  const peq = body.locator('.parametricEQ')
  await peq.locator('summary').click()
  await button(peq, t('Добавить полосу')).click()
  const handle = peq.locator('.peqHandle')
  await handle.scrollIntoViewIfNeeded()
  const dot = await handle.boundingBox()
  await page.mouse.move(dot.x + dot.width / 2, dot.y + dot.height / 2)
  await page.mouse.down()
  await page.mouse.move(dot.x + dot.width / 2 - 60, dot.y + dot.height / 2 - 15, { steps: 4 })
  await page.mouse.up()
  await saved(() => window.fixtureState.eq?.peq?.[0]?.hz < 1000 && window.fixtureState.eq.peq[0].db > 0)
  await handle.dblclick()
  await saved(() => window.fixtureState.eq?.peq?.[0]?.db === 0)
  await handle.press('ArrowUp')
  await saved(() => window.fixtureState.eq?.peq?.[0]?.db === 0.1)
  await peq.locator('summary').click()
  const apo = body.locator('.soundApo')
  await apo.locator('summary').click()
  await button(apo, t('Выбрать файл APO', 'Choose APO file')).waitFor()
  assert.equal(await apo.locator('input[type=file]').isVisible(), false)
  const text = 'Preamp: -4 dB\nFilter: ON PK Fc 250 Hz Gain 3 dB Q 1\n'.trimEnd() +
    '\nFilter: ON PK Fc 1600 Hz Gain -1 dB Q 2\n'.repeat(6) + 'Include: partial.txt'
  await apo.locator('input[type=file]').setInputFiles({ name: 'test.txt', mimeType: 'text/plain', buffer: Buffer.from(text) })
  const filters = apo.getByRole('checkbox')
  await filters.last().waitFor()
  await button(apo, t('Выбрать другой файл', 'Choose another file')).waitFor()
  const size = await filters.first().boundingBox()
  assert.equal(size.width, size.height)
  assert.equal(await filters.count(), 7)
  assert(await filters.last().isDisabled())
  assert.equal(await page.evaluate(() => window.fixtureState.eq.peq.length), 1)
  await filters.first().uncheck()
  await filters.last().check()
  await button(apo, t('Применить APO', 'Apply APO')).click()
  await saved(() => window.fixtureState.eq?.peq?.length === 6 && window.fixtureState.eq.preamp === -4)
  const profiles = body.locator('.soundProfiles')
  await profiles.locator('summary').click()
  await profiles.getByRole('textbox').fill('Headphones')
  await button(profiles, t('Сохранить звук', 'Save sound')).click()
  await saved(() => window.fixtureState.soundProfiles?.length === 1)
  await bands.selectOption('6')
  await button(profiles, t('Применить', 'Apply')).click()
  await saved(() => window.fixtureState.eq?.activeGrid === 31)
  await button(profiles, t('Вернуть предыдущий', 'Swap with previous')).click()
  await saved(() => window.fixtureState.eq?.bands === 6 && !window.fixtureState.eq.activeGrid)
  await button(profiles, t('Назначить выходу', 'Assign to output')).click()
  await saved(() => window.fixtureState.settings?.outputSound?.mock?.eq?.activeGrid === 31)
  await body.locator('summary').filter({ hasText: t('Баланс и стерео', 'Balance and stereo') }).click()
  await body.getByRole('switch', { name: t('Свести в моно', 'Fold to mono') }).check()
  await saved(() => window.fixtureState.settings.outputSound.mock.eq.mono)
  for (const width of [890, 480, 320]) {
    await page.setViewportSize({ width, height: 840 })
    const overflow = await page.locator('.soundFold, .prefBody').evaluateAll((nodes) => nodes
      .filter((node) => node.scrollWidth > node.clientWidth + 2).map((node) => [node.className, node.scrollWidth, node.clientWidth]))
    assert.deepEqual(overflow, [], JSON.stringify({ width, overflow }))
  }
  await page.setViewportSize({ width: 1120, height: 840 })
  if (en) assert.doesNotMatch(await body.innerText(), /[А-Яа-яЁё]/)
  await settings()
  await page.locator('.soundBands[data-count="31"]').waitFor()
  await profiles.locator('summary').click()
  assert.equal(await profiles.getByRole('combobox').locator('option').count(), 1)
  console.log('PASS', lang, 'grids, dragging, keyboard, double click, APO, profile A/B, assignment, persistence')
  await nav('Эффекты')
  await body.getByRole('switch', { name: t('Нормализация громкости') }).check()
  await body.locator('select:has(option[value=lufs])').selectOption('lufs')
  await body.getByRole('slider', { name: t('Целевая громкость', 'Target loudness') }).press('ArrowDown')
  await saved(() => window.fixtureState.settings.lufsTarget === -17)
  await page.locator('.mainPlay').click()
  await body.locator('.levelReadout').waitFor()
  await body.locator('.levelReadout summary').click()
  await saved(() => Object.values(window.fixtureState.soundAnalysis || {})[0]?.rate === 16000)
  const measured = await page.evaluate(() => Object.values(window.fixtureState.soundAnalysis)[0])
  assert(measured.first > 0.8 && measured.last < 29.3 && Math.abs(measured.lufs + 20) < 0.3)
  if (en) assert.doesNotMatch(await body.locator('.levelReadout').innerText(), /[А-Яа-яЁё]/)
  await nav('Звук')
  await body.locator('.signalPath').getByText(/LUFS.*-17/).waitFor()
  await button(body, t('Включить WASAPI Exclusive')).click()
  await body.locator('.signalPath').getByRole('status').filter({ hasText: /резервный|fallback/ }).waitFor()
  await nav('Воспроизведение')
  await body.locator('.transitionOptions summary').click()
  await body.locator('.transitionOptions select').selectOption('equalPower')
  await body.getByRole('slider', { name: t('Затухание перед сном', 'Sleep fade') }).press('ArrowRight')
  await saved(() => window.fixtureState.settings.sleepFade === 6 && window.fixtureState.settings.fadeCurve === 'equalPower')
  await body.getByRole('switch', { name: t('Пропускать тишину по краям') }).check()
  await body.getByRole('switch', { name: /Audio Test/ }).check()
  await saved(() => window.fixtureState.settings.keepAlbumEdges?.length === 1)
  await body.getByRole('button', { name: /^A ·/ }).click()
  await body.getByRole('button', { name: /^B ·/ }).click()
  await button(body, t('Сохранить A–B в WAV', 'Save A–B as WAV')).click()
  await body.locator('.clipExport [role=status]').waitFor()
  const clips = await page.evaluate(() => window.clips)
  assert.equal(clips.length, 1)
  assert.equal(clips[0].epoch, 14)
  assert.equal(clips[0].value.file, 'local')
  assert(clips[0].value.end - clips[0].value.start >= 0.3)
  await page.locator('.mainPlay').click()
  console.log('PASS', lang, 'worker range reads, LUFS cache, fallback diagnostics, album exclusions and mock clip IPC')
}

const browser = await chromium.launch({
  ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: 'chrome' }),
  headless: true,
  args: ['--mute-audio', '--disable-background-networking'],
})
try {
  const page = await browser.newPage({ viewport: { width: 1120, height: 840 }, serviceWorkers: 'block' })
  page.setDefaultTimeout(7500)
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  await page.route('**/*', synthetic)
  await page.routeWebSocket('**/*', (socket) => socket.close())
  await offline(page)
  await slotHandover(page)
  await page.addInitScript(bridge)
  for (const lang of ['ru', 'en']) await controls(page, lang)
  for (const mode of ['decoder', 'private']) {
    await page.goto(origin + '/?' + mode)
    await page.locator('.homeView').waitFor()
    await page.locator('.mainPlay').click()
    await page.locator('aside').getByRole('button', { name: 'Настройки', exact: true }).click()
    await page.locator('.prefsNav nav').getByRole('button', { name: 'Эффекты', exact: true }).click()
    await page.locator('.levelReadout').waitFor()
    await page.locator('.mainPlay').click()
    if (mode === 'private')
      assert.equal(await page.evaluate(() => window.fixtureState.soundAnalysis), undefined)
    else await page.waitForFunction(() => Object.values(window.fixtureState.soundAnalysis || {})[0]?.rate === 48000)
  }
  console.log('PASS standard decoder, worker transfer and private measurements stay in memory')
  assert.deepEqual(errors, [])
} finally {
  await browser.close()
}
