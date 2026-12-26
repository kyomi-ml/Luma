// Run only with host-test's isolated profile and muted WebView. No system mixer or sound device changes.
import { launch } from './host-test.mjs'
import { silentWave } from './fixture.mjs'
import { randomUUID } from 'node:crypto'
import { mkdirSync, writeFileSync } from 'node:fs'
import { resolve, join } from 'node:path'
import assert from 'node:assert/strict'

const profile = 'sound-' + randomUUID()
const dir = resolve('.cache/v05/qa-' + profile, 'nosociety-music/profile/v5')
mkdirSync(dir, { recursive: true })
const paths = {}
const files = ['quiet', 'loud', 'tail'].map((file, i) => {
  const signal = silentWave(10)
  const amplitude = [2400, 10500, 2400][i]
  for (let n = 0; n < 441000; n++)
    signal.writeInt16LE(Math.round(amplitude * Math.sin((n * 2 * Math.PI * 440) / 44100)), 44 + 2 * n)
  paths[file] = join(dir, file + '.wav')
  writeFileSync(paths[file], signal)
  return {
    id: 'local-' + file,
    file,
    artist: 'QA',
    title: '0' + (i + 1) + ' ' + file,
    seconds: 10,
    album: i < 2 ? 'Continuous' : 'Next',
    bpm: 120,
    genre: 'Test',
  }
})
writeFileSync(join(dir, 'files.json'), JSON.stringify(paths))

await launch(
  async (p) => {
    await p.addInitScript(
      (fixture) => {
        let api
        window.fixtureDevice = 'test-a'
        Object.defineProperty(window, 'music', {
          get: () => api,
          set(v) {
            api = {
              ...v,
              async call(name, ...args) {
                // Seed before the first render, so a pending device detection cannot overwrite
                // the test settings with the defaults of the previous page.
                if (name === 'storageMount') {
                  const mounted = await v.call(name, ...args)
                  await v.call('storageWrite', fixture)
                  return mounted
                }
                if (name === 'device') return { id: window.fixtureDevice, name: window.fixtureDevice }
                if (name === 'chart') return []
                if (name === 'checkVersion') return { update: false }
                return v.call(name, ...args)
              },
            }
          },
        })
        // Tap the real master gain, then route the output to zero. Host-test also uses --mute-audio.
        const nativeConnect = AudioNode.prototype.connect
        const media = AudioContext.prototype.createMediaElementSource
        const elements = [],
          starts = [],
          ends = [],
          samples = []
        let analyzer, data, sampler
        AudioContext.prototype.createMediaElementSource = function (audio) {
          elements.push(audio)
          audio.addEventListener('playing', () => {
            if (!starts.some((s) => s.src === audio.currentSrc))
              starts.push({ at: performance.now(), src: audio.currentSrc })
          })
          audio.addEventListener('ended', () => ends.push(performance.now()))
          return media.call(this, audio)
        }
        AudioNode.prototype.connect = function (target, ...args) {
          if (target !== this.context.destination || !(this instanceof GainNode))
            return nativeConnect.call(this, target, ...args)
          const sink = this.context.createGain()
          sink.gain.value = 0
          nativeConnect.call(this, sink)
          nativeConnect.call(sink, target)
          if (!analyzer && elements.length === 2) {
            analyzer = this.context.createAnalyser()
            analyzer.fftSize = 1024
            data = new Float32Array(analyzer.fftSize)
            nativeConnect.call(this, analyzer)
            sampler = setInterval(() => {
              if (!starts.length || samples.length > 2400) return
              analyzer.getFloatTimeDomainData(data)
              let peak = 0,
                power = 0
              for (const v of data) {
                peak = Math.max(peak, Math.abs(v))
                power += v * v
              }
              samples.push({
                at: performance.now(),
                track: starts.length,
                rms: Math.sqrt(power / data.length),
                peak,
                overlap: elements.every((a) => !a.paused),
              })
            }, 20)
          }
          return target
        }
        window.audioProbe = {
          inspect: () => ({
            starts: starts.map((x) => Math.round(x.at)),
            ends: ends.map(Math.round),
            samples: samples.length,
            peak: Math.max(...samples.map((s) => s.peak)),
            elements: elements.map((a) => [a.currentTime, a.duration, a.paused, a.readyState, a.error?.code]),
          }),
          done: () => starts.length >= 3 && performance.now() - starts[2].at > 4800,
          report: () => {
            clearInterval(sampler)
            const levels = starts.map(({ at }, index) => {
              const plateau = samples.filter(
                (s) => s.track === index + 1 && s.at > at + 2600 && s.at < at + 5200,
              )
              return plateau.reduce((n, s) => n + s.rms, 0) / plateau.length
            })
            const album = samples.filter((s) => s.at < starts[1].at)
            const overlap = samples.filter((s) => s.track === 3 && s.overlap)
            return {
              levels,
              peak: Math.max(...samples.map((s) => s.peak)),
              gapMs: starts[1].at - ends[0],
              albumOverlap: album.some((s) => s.overlap),
              transitionMs: overlap.length ? overlap.at(-1).at - overlap[0].at : 0,
            }
          },
        }
      },
      {
        files,
        queue: files,
        position: 0,
        volume: 0.04,
        settings: {
          autoplay: false,
          updates: false,
          sounds: false,
          originals: false,
          gapless: true,
          rate: 1,
          fade: 4,
          normalize: true,
          adaptiveTransition: true,
          outputs: { 'test-a': '', 'test-b': '' },
          outputSound: { 'test-a': { volume: 0.04 }, 'test-b': { volume: 0.38 } },
        },
      },
    )
    await p.reload()
    await p.locator('main').waitFor()
    const options = await p.evaluate(async () => {
      const { settings } = await window.music.call('storageRead')
      return [settings?.normalize, settings?.adaptiveTransition, settings?.gapless]
    })
    assert.deepEqual(options, [true, true, true])
    const defer = p.getByText('Решить позже', { exact: true })
    if (await defer.isVisible()) await defer.click()
    await p.locator('aside').getByRole('radio', { name: 'Мои файлы', exact: true }).click()
    await p.getByTitle('Микс на время', { exact: true }).first().click()
    const mix = p.locator('dialog .mixBody')
    await mix.getByLabel('Жанр', { exact: true }).selectOption('Test')
    await mix.getByLabel('Минимальный BPM').fill('140')
    await mix.getByText(/расширьте диапазон BPM/).waitFor()
    await mix.getByLabel('Минимальный BPM').fill('100')
    assert.equal(await mix.locator('.mixRows li').count(), 3)
    await mix.getByRole('radio', { name: 'Ко времени', exact: true }).click()
    await mix.locator('input[type=time]').waitFor()
    await p.keyboard.press('Escape')
    await p.locator('.track[data-track="local-quiet"] .artButton').click()
    await p.locator('.mainPlay[aria-label="Пауза"]').waitFor()
    try {
      await p.waitForFunction(() => window.audioProbe.done(), null, { timeout: 35000, polling: 200 })
    } catch (error) {
      console.log('Audio timeout', await p.evaluate(() => window.audioProbe.inspect()))
      throw error
    }
    const observed = await p.evaluate(() => window.audioProbe.report())
    await p.locator('.mainPlay').click()
    console.log('Web Audio fixture', observed)
    const [quiet, loud] = observed.levels
    assert(quiet > 0 && loud > 0 && loud / quiet > 0.5 && loud / quiet < 2.25)
    assert(observed.peak > 0 && observed.peak < 0.1)
    assert(!observed.albumOverlap)
    assert(Math.abs(observed.gapMs) < 500)
    assert(observed.transitionMs > 1500 && observed.transitionMs < 4500)
    const switchOutput = async (id, value) => {
      await p.evaluate((id) => {
        window.fixtureDevice = id
        navigator.mediaDevices?.dispatchEvent(new Event('devicechange'))
      }, id)
      await p.waitForFunction(
        (value) => Number(document.querySelector('input[aria-label="Громкость"]')?.value) === value,
        value,
      )
    }
    await switchOutput('test-b', 0.38)
    await switchOutput('unknown', 0.25)
    await switchOutput('test-a', 0.04)
    await p.getByTitle('Статистика', { exact: true }).first().click()
    await p.locator('.listeningCalendar').waitFor()
    const summary = await p.evaluate(() =>
      window.music.call('listenSummary', { from: 0, to: Date.now() + 1 }),
    )
    assert(summary.ms > 15000 && summary.ms < 32000)
    const journal = await p.evaluate(async () => (await window.music.call('storageRead')).journal)
    assert.equal(journal.length, 3)
    assert(journal.every((t) => t.skipped === false))
    console.log('PASS muted Web Audio, two simulated outputs, timed mix, automatic handover and actual time')
  },
  { profile, exe: process.env.TEST_EXE, fixed: !!process.env.TEST_FIXED },
)
