import { launch } from './host-test.mjs'
import { writeFileSync, mkdirSync } from 'node:fs'
import assert from 'node:assert/strict'
const run = process.argv.slice(2).find(arg => !arg.startsWith('--')) || 'tabs'
assert(/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}$/.test(run), 'Expected a local run name')
const dir = '.cache/qa070/' + run
mkdirSync(dir, { recursive: true })
const record = process.argv.includes('--record')
await launch(
  async (p) => {
    const session = await p.context().newCDPSession(p)
    const tabs = p.locator('.libraryTabs')
    await tabs.waitFor()
    const items = tabs.getByRole('radio')
    await p.waitForTimeout(600)
    const box = await tabs.boundingBox()
    const targets = await items.evaluateAll((els) =>
      els.map((el) => {
        const { x, y, width, height } = el.getBoundingClientRect()
        return { x: x + width / 2, y: y + height / 2, w: width, h: height, label: el.innerText }
      }),
    )
    assert.deepEqual(targets.map(({ label }) => label), [
      'Главная', 'Поиск', 'Медиатека', 'Мне нравится', 'История', 'Мои файлы',
    ])
    const last = targets.length - 1
    const dim = await p.evaluate(() => [innerWidth, innerHeight])
    const frames = []
    if (record) {
      session.on('Page.screencastFrame', ({ data, metadata, sessionId }) => {
        session.send('Page.screencastFrameAck', { sessionId }).catch(() => {})
        frames.push({ data, ts: metadata.timestamp * 1000 })
      })
      await session.send('Page.startScreencast', {
        format: 'png',
        everyNthFrame: 1,
        maxWidth: dim[0],
        maxHeight: dim[1],
      })
    }
    await p.evaluate(() => {
      const root = document.querySelector('.libraryTabs'),
        trace = (window.trace = { samples: [], events: [], run: true })
      let start = 0
      trace.tasks = []
      const obs = new PerformanceObserver((entries) => {
        for (const entry of entries.getEntries()) {
          const {
            duration,
            blockingDuration,
            renderStart,
            startTime,
            styleAndLayoutStart,
            scripts = [],
          } = entry
          trace.tasks.push([
            Math.round(performance.timeOrigin + startTime - start),
            duration,
            blockingDuration,
            Math.round(renderStart - startTime),
            Math.round(styleAndLayoutStart - renderStart),
            scripts.map((s) => [
              s.invoker,
              Math.round(s.duration),
              s.sourceFunctionName,
              s.sourceCharPosition,
            ]),
          ])
        }
      })
      if (PerformanceObserver.supportedEntryTypes.includes('long-animation-frame'))
        obs.observe({ type: 'long-animation-frame' })
      for (const ev of ['pointerdown', 'pointerup', 'click', 'keydown'])
        root.addEventListener(
          ev,
          (e) => {
            start ||= performance.timeOrigin + performance.now()
            trace.origin = start
            trace.events.push([
              ev,
              performance.timeOrigin + performance.now() - start,
              performance.now() - e.timeStamp,
            ])
          },
          true,
        )
      requestAnimationFrame(function tick(t) {
        const on = root.querySelector('[aria-checked=true]'),
          shown = root.querySelector('[data-glass-highlight]')
        const base = root.querySelector('[data-glass-base]'),
          c = root.querySelector('canvas')
        trace.samples.push([
          performance.timeOrigin + t,
          +root.hasAttribute('data-glass-moving'),
          +root.hasAttribute('data-glass-traveling'),
          on?.innerText,
          shown ? Number(getComputedStyle(shown).opacity) : 0,
          Number(getComputedStyle(c).opacity),
          base?.getBoundingClientRect().y,
          base?.getBoundingClientRect().height,
        ])
        if (trace.run) requestAnimationFrame(tick)
      })
    })
    const click = async (i) => p.mouse.click(targets[i].x, targets[i].y)
    await p.mouse.move(targets[last].x, targets[last].y)
    await p.waitForTimeout(170)
    await click(last)
    await p.waitForTimeout(2100)
    if (record) {
      await session.send('Page.stopScreencast')
      frames.push({
        data: (await p.screenshot()).toString('base64'),
        ts: await p.evaluate(() => performance.timeOrigin + performance.now()),
      })
    }
    const trace = await p.evaluate(() => {
      window.trace.run = false
      return window.trace
    })
    const samples = trace.samples.map(([t, ...rest]) => [+(t - trace.origin).toFixed(2), ...rest])
    const changes = samples.filter(
      (row, i) => !i || row.slice(1, 5).join() !== samples[i - 1].slice(1, 5).join(),
    )
    console.log(dim, box, trace.events, changes, JSON.stringify(trace.tasks))
    const dt = samples
      .slice(1)
      .map((a, i) => a[0] - samples[i][0])
      .sort((a, b) => a - b)
    console.log(
      'intervals',
      dt.length,
      [0.5, 0.95, 1].map((n) => dt[Math.floor((dt.length - 1) * n)]),
    )
    let luma = []
    if (record) {
      const pics = frames.filter((f) => f.ts >= trace.origin - 280)
      const result = await p.evaluate(
        async ({ pics, box, dim, target, origin }) => {
          const w = Math.ceil(box.width) + 12,
            h = Math.ceil(box.height) + 16,
            cols = 6,
            rows = Math.ceil(pics.length / cols)
          const board = document.createElement('canvas')
          board.width = cols * w
          board.height = rows * (h + 20)
          const g = board.getContext('2d', { willReadFrequently: true })
          g.fillStyle = 'black'
          g.fillRect(0, 0, board.width, board.height)
          g.fillStyle = 'white'
          g.font = '13px monospace'
          const luma = []
          for (let i = 0; i < pics.length; i++) {
            const f = pics[i],
              img = new Image()
            img.src = 'data:image/png;base64,' + f.data
            await img.decode()
            const scale = img.width / dim[0],
              x = (i % cols) * w,
              y = Math.floor(i / cols) * (h + 20),
              ms = Math.round(f.ts - origin)
            g.drawImage(img, (box.x - 6) * scale, (box.y - 8) * scale, w * scale, h * scale, x, y, w, h)
            const arr = g.getImageData(x + w - 40, y, 8, h).data
            const norm = Array.from({ length: h }, (_, j) => arr[j * 32 + 4])
            const avg = (j) => norm.slice(j - 5, j + 5).reduce((a, b) => a + b) / 10
            const value = avg(Math.round(target.y - box.y + 8))
            let max = 0,
              center = 0
            for (let j = 7; j < h - 7; j++) {
              const v = avg(j)
              if (v > max) {
                max = v
                center = j
              }
            }
            luma.push([ms, Math.round(value), Math.round(max), center])
            g.fillText(ms + 'ms   ' + Math.round(value) + ' / ' + Math.round(max), x + 6, y + h + 14)
          }
          const strip = document.createElement('canvas')
          const offsets = [-50, 25, 55, 80, 110, 150, 210, 280, 400, 520, 950, 1600]
          strip.width = 6 * w
          strip.height = 2 * (h + 20)
          const s = strip.getContext('2d')
          offsets.forEach((offset, n) => {
            const i = luma.reduce(
              (best, row, j) => (Math.abs(row[0] - offset) < Math.abs(luma[best][0] - offset) ? j : best),
              0,
            )
            s.drawImage(
              board,
              (i % cols) * w,
              Math.floor(i / cols) * (h + 20),
              w,
              h + 20,
              (n % 6) * w,
              Math.floor(n / 6) * (h + 20),
              w,
              h + 20,
            )
          })
          return {
            data: board.toDataURL('image/png').split(',')[1],
            strip: strip.toDataURL('image/png').split(',')[1],
            luma,
          }
        },
        { pics, box, dim, target: targets[last], origin: trace.origin },
      )
      writeFileSync(dir + '/frames.png', Buffer.from(result.data, 'base64'))
      writeFileSync(dir + '/strip.png', Buffer.from(result.strip, 'base64'))
      luma = result.luma
      console.log(
        'captured',
        luma.length,
        'frames',
        JSON.stringify(
          luma.filter((row, i) => i === 0 || Math.abs(row[1] - luma[i - 1][1]) > 2 || i === luma.length - 1),
        ),
      )
    }
    writeFileSync(
      dir + '/trace.json',
      JSON.stringify({ dim, box, targets, events: trace.events, samples, luma }),
    )
    assert.equal(await tabs.locator('[aria-checked=true]').innerText(), targets[last].label)
    assert(!samples.at(-1)[1])

    const current = tabs.locator('[aria-checked=true]')
    const pill = tabs.locator('[data-glass-base]')
    const stable = async (i) => {
      await p.waitForFunction(() => !document.querySelector('.libraryTabs').hasAttribute('data-glass-moving'))
      assert.equal(await current.getAttribute('aria-label'), targets[i].label)
      const a = await pill.boundingBox(),
        b = await current.boundingBox()
      assert(a && b)
      for (const k of ['x', 'y', 'width', 'height'])
        assert(Math.abs(a[k] - b[k]) < 0.51, k + ': ' + a[k] + ' vs ' + b[k])
    }
    await stable(last)
    const moving = samples.filter((row) => row[1])
    assert(moving.length > 2)
    const end = moving.at(-1)[0],
      post = samples.filter((row) => row[0] > end)
    assert(end < 900 && post.at(-1)[0] - end >= 1000)
    assert(
      post.every((row) => !row[1] && !row[2] && row[4] === 0 && Math.abs(row[6] - post.at(-1)[6]) < 0.05),
    )
    const centers = samples.map((row) => row[6] + row[7] / 2)
    assert(centers.every((v, i) => !i || v >= centers[i - 1] - 0.1))
    assert(Math.max(...centers) <= targets[last].y + 0.1)
    const rim = await pill.evaluate((el) => [
      getComputedStyle(el).backdropFilter,
      el.querySelector('feImage').getAttribute('href')?.startsWith('data:image/png'),
    ])
    assert(rim[0].includes('url') && rim[1])
    if (record) {
      const landing = luma.filter(([ms]) => ms > end)
      assert(landing.length >= 2)
      assert(Math.max(...luma.map((row) => row[2])) < 170, 'Unexpected white flash')
      assert(
        Math.max(...landing.map((row) => row[1])) - Math.min(...landing.map((row) => row[1])) < 25,
        'Unexpected change in selected tint',
      )
    }
    console.log(
      'PASS single slide, stable at',
      end,
      'ms, observed',
      Math.round(post.at(-1)[0] - end),
      'ms after',
    )
    // Measure the turn in the WebView itself. Two boundingBox calls around
    // a WebDriver round trip can straddle several frames on a busy machine.
    await tabs.evaluate((root) => {
      const top = () => root.querySelector('[data-glass-base]').getBoundingClientRect().y
      root.addEventListener('pointerdown', () => {
        window.turn = { from: top() }
        root.addEventListener('pointerdown', () => {
          window.turn.mid = top()
          window.turn.moving = root.hasAttribute('data-glass-moving')
          root.addEventListener('click', () => {
            requestAnimationFrame(() => { window.turn.reverse = top() })
          }, { capture: true, once: true })
        }, { capture: true, once: true })
      }, { capture: true, once: true })
    })
    await click(2)
    await p.waitForFunction(() => {
      const root = document.querySelector('.libraryTabs')
      return root.hasAttribute('data-glass-moving') &&
        root.querySelector('[data-glass-base]').getBoundingClientRect().y < window.turn.from - 35
    })
    await click(last)
    await p.waitForFunction(() => Number.isFinite(window.turn.reverse))
    const { mid, reverse, moving: interrupted } = await p.evaluate(() => window.turn)
    console.log('Reversal at pointerdown and next frame', mid, reverse)
    assert(interrupted)
    assert(Math.abs(reverse - mid) < 55 && mid > targets[2].y)
    await p.waitForTimeout(78)
    await click(3)
    await stable(3)
    await p.mouse.move(targets[3].x, targets[3].y)
    await p.mouse.down()
    await p.mouse.move(targets[last - 1].x, targets[last - 1].y, { steps: 10 })
    await p.waitForTimeout(140)
    const drag = await pill.boundingBox()
    assert(Math.abs(drag.y + drag.height / 2 - targets[last - 1].y) < 4)
    await p.mouse.up()
    await stable(last - 1)
    await current.press('ArrowDown')
    await stable(last)
    console.log('PASS rapid reversals, drag, keyboard')
    await session.send('Emulation.setDeviceMetricsOverride', {
      width: 870,
      height: 645,
      deviceScaleFactor: 1.25,
      mobile: false,
    })
    await p.waitForTimeout(210)
    await items.nth(2).click()
    await stable(2)
    await session.send('Emulation.clearDeviceMetricsOverride')
    await p.waitForTimeout(200)
    await stable(2)
    await p.emulateMedia({ reducedMotion: 'reduce' })
    await pill.waitFor({ state: 'detached' })
    await items.nth(4).click()
    assert.equal(await current.getAttribute('aria-label'), targets[4].label)
    assert.equal(
      await current.locator('[data-glass-highlight]').evaluate((el) => getComputedStyle(el).opacity),
      '1',
    )
    await p.emulateMedia({ reducedMotion: 'no-preference' })
    await pill.waitFor()
    await stable(4)
    await p.getByRole('button', { name: 'Настройки', exact: true }).click()
    await p.locator('.prefsNav').getByText('Интерфейс', { exact: true }).click()
    await p.getByLabel('Снизить прозрачность').check()
    await p.locator('.prefsNav').getByRole('button').first().click()
    await tabs.waitFor()
    await items.nth(last).click()
    assert.equal(
      await current.locator('[data-glass-highlight]').evaluate((el) => getComputedStyle(el).opacity),
      '1',
    )
    assert.equal(await pill.count(), 0)
    console.log('PASS compact + 125%, system reduced motion, reduced transparency')
  },
  { exe: process.env.TEST_EXE },
)
