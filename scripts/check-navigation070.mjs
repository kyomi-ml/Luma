import { launch } from './host-test.mjs'
import assert from 'node:assert/strict'

// Visit every sidebar entry in order and return to the first. Measure without PNG encoding.
// The hardware and page contents affect timing, but not where the lens must land.
await launch(
  async (p) => {
    const root = p.locator('.libraryTabs')
    await root.waitFor()
    await p.waitForTimeout(650)
    const tabs = root.getByRole('radio')
    assert.equal(await tabs.count(), 8)
    const position = async (i) => {
      const box = await tabs.nth(i).boundingBox()
      return [box.x + box.width / 2, box.y + box.height / 2]
    }
    for (const i of [1, 2, 3, 4, 5, 6, 7, 0]) {
      const [x, y] = await position(i)
      await p.mouse.move(x, y)
      await p.waitForTimeout(140)
      const trace = await p.evaluateHandle(() => {
        const root = document.querySelector('.libraryTabs')
        const base = root.querySelector('[data-glass-base]')
        const bench = { frames: [], active: true }
        root.addEventListener(
          'pointerdown',
          (e) => {
            bench.start = e.timeStamp
            bench.input = performance.now() - bench.start
          },
          { capture: true, once: true },
        )
        requestAnimationFrame(function frame(t) {
          if (!bench.active) return
          const rect = base.getBoundingClientRect()
          if (bench.start)
            bench.frames.push([
              t - bench.start,
              rect.top + rect.height / 2,
              root.hasAttribute('data-glass-moving'),
            ])
          requestAnimationFrame(frame)
        })
        return bench
      })
      await p.mouse.click(x, y)
      await p.waitForTimeout(1640)
      const { frames, input } = await trace.evaluate((b) => {
        b.active = false
        return b
      })
      await trace.dispose()
      const pulse = frames.filter((f) => f[2])
      assert(pulse.length > 1)
      const end = pulse.at(-1)[0]
      const after = frames.filter((f) => f[0] > end)
      assert(after.at(-1)[0] - end >= 1000)
      assert(after.every((f) => Math.abs(f[1] - y) < 0.51))
      assert.equal(await tabs.nth(i).getAttribute('aria-checked'), 'true')
      const dt = pulse
        .slice(1)
        .map((v, n) => v[0] - pulse[n][0])
        .sort((a, b) => a - b)
      const pct = (n) => Number(dt[Math.floor((dt.length - 1) * n)].toFixed(1))
      console.log(
        'PASS',
        await tabs.nth(i).getAttribute('aria-label'),
        JSON.stringify({
          input: +input.toFixed(1),
          end: Math.round(end),
          after: Math.round(after.at(-1)[0] - end),
          frames: pulse.length,
          p50: pct(0.5),
          p95: pct(0.95),
          max: pct(1),
        }),
      )
    }
  },
  { exe: process.env.TEST_EXE },
)
