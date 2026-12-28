import assert from 'node:assert/strict'
import { build } from 'esbuild'
import { chromium } from 'playwright-core'
import { graphicsTestArgs } from './graphics-test-options.mjs'

// Exercise the actual components, GLSL and glass snapshot code in isolation. No player or audio device.
const fixture = `
import {createRoot} from 'react-dom/client'
import {Fabric,Wave,Spectrum} from './src/graphics.jsx'
import {Ambience} from './src/ambience.jsx'
import {drawDom, proceduralCanvases} from './src/components/liquid-glass/dom-snapshot.ts'
const engine={spectrum: {frequencyBinCount:512, getByteFrequencyData(bytes) {
  if(bytes.length>12) window.meterReads++
  bytes.fill(48)
}}}
window.meterReads=0
window.gradientSnapshot=()=>{
  const source=document.createElement('div')
  source.style.cssText='position:fixed;left:0;top:0;width:511px;height:53px'
  document.body.appendChild(source)
  const canvas=document.createElement('canvas')
  canvas.width=511
  canvas.height=53
  const ctx=canvas.getContext('2d',{willReadFrequently:true})
  const sample=(css,width)=>{
    ctx.clearRect(0,0,511,53)
    source.style.width=width+'px'
    source.style.backgroundImage=css
    drawDom(ctx,source,{origin:source.getBoundingClientRect()})
    return [0,Math.floor(width/2),width-1].map(x=>ctx.getImageData(x,26,1,1).data[0])
  }
  const light='linear-gradient(90deg, black, white)'
  const result=[
    sample(light,511),sample(light,511),sample(light,83),
    sample('linear-gradient(90deg, white, black)',83),
    sample('radial-gradient(circle 23px, white, black)',83)
  ]
  source.style.backgroundColor='black'
  source.style.backgroundImage='none'
  source.style.width='511px'
  const masked=document.createElement('div')
  masked.style.cssText='width:100%;height:100%;background:white;mask-image:linear-gradient(90deg, transparent, black)'
  source.appendChild(masked)
  result.push(sample('none',511),sample('none',83))
  source.remove()
  return result
}
const root=createRoot(document.querySelector('main'))
const props={playing:true,motion:true,eco:false,show:true}
window.view=opts=>{
  Object.assign(props,opts)
  const {playing,motion,eco,show,cover}=props
  root.render(<div className="shell" data-still={!motion||undefined} data-eco={eco||undefined}>
    <Fabric motion={motion} eco={eco}/>
    <div className="hero">{show && <Wave engine={engine} playing={playing} motion={motion} eco={eco}/>}</div>
    <div className="eq"><Spectrum engine={engine} playing={playing}/></div>
    <Ambience enabled cover={cover} />
  </div>)
}
window.snapshot=selector=>{
  const canvas=document.querySelector(selector)
  if(!canvas||!proceduralCanvases.has(canvas))return 0
  const origin=canvas.getBoundingClientRect()
  const copy=document.createElement('canvas')
  copy.width=origin.width
  copy.height=origin.height
  const ctx=copy.getContext('2d',{willReadFrequently:true})
  drawDom(ctx,canvas,{origin})
  const bytes=ctx.getImageData(0,0,copy.width,copy.height).data
  let bright=0
  for(let i=0;i<bytes.length;i+=4) if(bytes[i]>30&&bytes[i+3]>16)bright++
  return bright
}
view({})
`
const html = `<style>body{margin:0}.fabric canvas,.hero,.wave{width:100%;height:160px}
.eq{position:fixed;top:380px}.ambience{transition:opacity .15s}</style>
<main></main><script type=module src="/entry.js"></script>`
const options = {
  bundle: true,
  write: false,
  format: 'esm',
  jsx: 'automatic',
  define: { 'process.env.NODE_ENV': '"production"' },
}
const bundle = async (input) => (await build({ ...options, ...input })).outputFiles[0].text
const entry = await bundle({ stdin: { contents: fixture, loader: 'jsx', resolveDir: process.cwd() } })
const worker = await bundle({ entryPoints: ['src/graphics.worker.js'] })
const origin = 'http://127.0.0.1:48909'

function instrument(mode) {
  if (typeof window !== 'undefined') {
    self.fabricReady = 0
    document.addEventListener('fabric-ready', () => self.fabricReady++)
    if (mode === 'fallback' || mode === 'no-gl') window.Worker = undefined
    if (mode === 'no-gl') {
      const get = HTMLCanvasElement.prototype.getContext
      HTMLCanvasElement.prototype.getContext = function (type, ...rest) {
        return type === 'webgl2' ? null : get.call(this, type, ...rest)
      }
    }
  }
  self.measure = { fabric: 0, wave: 0, spectrum: 0, changes: 0, links: 0 }
  const drawing = (
    typeof window === 'undefined' ? OffscreenCanvasRenderingContext2D : CanvasRenderingContext2D
  ).prototype
  const clear = drawing.clearRect
  drawing.clearRect = function (...args) {
    if (this.canvas.width === 800 && this.canvas.height === 106) measure.spectrum++
    return clear.apply(this, args)
  }
  const proto = WebGL2RenderingContext.prototype
  const link = proto.linkProgram,
    draw = proto.drawArrays
  proto.linkProgram = function (...args) {
    measure.links++
    return link.apply(this, args)
  }
  proto.drawArrays = function (...args) {
    if (args[0] === this.TRIANGLE_STRIP) self.ribbon = this
    measure[args[0] === this.TRIANGLES ? 'fabric' : 'wave']++
    return draw.apply(this, args)
  }
  const c = (typeof window === 'undefined' ? OffscreenCanvas : HTMLCanvasElement).prototype
  for (const key of ['width', 'height']) {
    const desc = Object.getOwnPropertyDescriptor(c, key)
    Object.defineProperty(c, key, {
      ...desc,
      set(v) {
        if (typeof window === 'undefined' || this.matches('.wave,.fabric canvas')) measure.changes++
        desc.set.call(this, v)
      },
    })
  }
}
async function recover(page) {
  for (const context of [...page.workers(), page]) {
    const active = await context.evaluate(() => {
      const ext = self.ribbon?.getExtension('WEBGL_lose_context')
      if (!ext) return false
      self.restoreContext = () => ext.restoreContext()
      ext.loseContext()
      return true
    })
    if (!active) continue
    await page.waitForSelector('.wave[hidden]', { state: 'attached' })
    assert.equal(await page.evaluate(() => snapshot('.wave')), 0)
    await context.evaluate(() => self.restoreContext())
    await page.waitForFunction(() => snapshot('.wave') > 100)
    return
  }
  throw Error('Could not simulate WebGL context loss')
}

async function covers(page) {
  const white =
    '<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><rect width="12" height="12" fill="white"/></svg>'
  const { promise, resolve } = Promise.withResolvers()
  await page.route('**/tone-*.svg', async (route) => {
    if (route.request().url().endsWith('late.svg')) await promise
    return route.fulfill({ contentType: 'image/svg+xml', body: white })
  })
  await page.evaluate(() => {
    document.documentElement.dataset.windowZoom = ''
    window.dispatchEvent(new Event('window-zoom-start'))
    view({ cover: '/tone-white.svg' })
  })
  await page.waitForTimeout(100)
  assert.equal(await page.locator('.ambience').evaluate((el) => +el.style.opacity), 0)
  await page.evaluate(() => {
    delete document.documentElement.dataset.windowZoom
    window.dispatchEvent(new Event('window-zoom-end'))
  })
  await page.waitForFunction(() => +document.querySelector('.ambience').style.opacity > 0.074)
  const pending = page.waitForRequest('**/tone-late.svg')
  await page.evaluate(() => view({ cover: '/tone-late.svg' }))
  await pending
  const opacity = () => page.locator('.ambience').evaluate((el) => +el.style.opacity)
  assert((await opacity()) > 0.074, 'The previous cover flashed dark while decoding')
  await page.evaluate(() => view({ cover: null }))
  await page.waitForFunction(() => +document.querySelector('.ambience').style.opacity === 0)
  resolve()
  await page.waitForTimeout(100)
  assert.equal(await opacity(), 0, 'A stale cover changed the next profile')
}
async function stats(page) {
  const sources = await Promise.all(
    [page, ...page.workers()].map((target) => target.evaluate(() => self.measure)),
  )
  const total = { changes: 0, links: 0, fabric: 0, wave: 0, spectrum: 0 }
  for (const s of sources) {
    for (const key of Object.keys(total)) total[key] += s[key]
  }
  return { ...total, meter: await page.evaluate(() => meterReads) }
}
async function checkSize(page, width) {
  await page.waitForFunction((width) => {
    const fabric = document.querySelector('.fabric canvas')
    const wave = document.querySelector('.wave')
    return (
      fabric.clientWidth === width &&
      fabric.width === Math.round(width * 0.44) &&
      wave.clientWidth === width &&
      wave.width === width
    )
  }, width)
}
async function slowDrag(page) {
  // Simulate a slow main frame clock, keeping the real OffscreenCanvas workers
  // unthrottled. The old 70 ms worker timeout cleared both buffers almost
  // every step, even though a drag was still in progress on the main thread.
  const before = await stats(page)
  await page.evaluate(async () => {
    const request = window.requestAnimationFrame.bind(window)
    const cancel = window.cancelAnimationFrame.bind(window)
    const pending = new Map()
    let id = 0
    window.requestAnimationFrame = (cb) => {
      pending.set(--id, cb)
      return id
    }
    window.cancelAnimationFrame = (id) => (id < 0 ? pending.delete(id) : cancel(id))
    try {
      for (let i = 1; i <= 17; i++) {
        document.querySelector('.shell').style.width = 686 + i * 2 + 'px'
        await new Promise((resolve) => setTimeout(resolve, 120))
        const now = await new Promise(request)
        const callbacks = [...pending.values()]
        pending.clear()
        for (const cb of callbacks) cb(now)
      }
    } finally {
      window.requestAnimationFrame = request
      window.cancelAnimationFrame = cancel
      for (const cb of pending.values()) request(cb)
    }
  })
  await checkSize(page, 720)
  const changes = (await stats(page)).changes - before.changes
  assert(changes > 0 && changes <= 4, 'Small slow resize caused ' + changes + ' buffer changes')
  console.log('PASS slow drag, 17 steps,', changes, 'buffer changes, final width 720')
}
async function check(browser, mode) {
  const page = await browser.newPage({ viewport: { width: 720, height: 540 }, serviceWorkers: 'block' })
  try {
    page.setDefaultTimeout(5000)
    const errors = []
    page.on('pageerror', (e) => errors.push(e.message))
    await page.addInitScript(instrument, mode)
    await page.route('**/*', (route) => {
      const url = new URL(route.request().url())
      if (url.origin !== origin) return route.abort()
      if (url.pathname === '/') return route.fulfill({ contentType: 'text/html', body: html })
      if (url.pathname === '/entry.js') return route.fulfill({ contentType: 'text/javascript', body: entry })
      if (url.pathname === '/graphics.worker.js' && mode !== 'blocked')
        return route.fulfill({
          contentType: 'text/javascript',
          body: '(' + instrument.toString() + ')();' + worker,
        })
      return route.abort()
    })
    await page.goto(origin)
    if (mode === 'no-gl') {
      const [wide, cached, small, reversed, radial, mask, resizedMask] = await page.evaluate(() =>
        gradientSnapshot(),
      )
      assert.deepEqual(wide, cached)
      for (const [left, middle, right] of [wide, small, reversed.reverse(), mask, resizedMask])
        assert(left < 6 && Math.abs(middle - 128) < 5 && right > 248, 'Reflection lost its gradient')
      assert(radial[0] < 6 && radial[1] > 245 && radial[2] < 6, 'Reflection lost its radial falloff')
      await page.locator('.wave[hidden]').waitFor({ state: 'attached' })
      await page.waitForFunction(() => fabricReady === 1)
      assert.deepEqual(errors, [])
      console.log('PASS unavailable WebGL fallback')
      return
    }
    await page.waitForFunction(() => snapshot('.fabric canvas') > 100 && snapshot('.wave') > 100)
    assert.equal(await page.evaluate(() => fabricReady), 1)
    await page.waitForTimeout(140)
    if (mode === 'worker') assert.equal(page.workers().length, 3, 'A graphics worker was not started')
    if (mode === 'blocked') {
      assert.deepEqual(errors, [])
      console.log('PASS blocked worker, glass snapshots available on main')
      return
    }
    const before = await stats(page)
    assert(before.meter > 0 && before.spectrum > 0, 'Missing EQ measurements')
    await page.evaluate(() => {
      document.documentElement.dataset.windowZoom = ''
      window.dispatchEvent(new Event('window-zoom-start'))
    })
    await page.waitForTimeout(80)
    const a = await stats(page)
    await page.waitForTimeout(170)
    const b = await stats(page)
    assert(
      await page.evaluate(() => snapshot('.fabric canvas') > 100 && snapshot('.wave') > 100),
      'Empty glass snapshot during zoom',
    )
    assert.equal(b.meter, a.meter, 'The spectrum kept running during zoom')
    for (const k of ['fabric', 'wave', 'spectrum']) assert.equal(b[k], a[k])
    await page.evaluate(() => {
      delete document.documentElement.dataset.windowZoom
      window.dispatchEvent(new Event('window-zoom-end'))
    })
    await page.waitForTimeout(140)
    const resumed = await stats(page)
    for (const k of ['fabric', 'wave', 'spectrum']) assert(resumed[k] > b[k])
    assert.equal(resumed.changes, b.changes, 'No resize was needed after zoom')
    await page.evaluate(async () => {
      for (let i = 0; i < 18; i++) {
        document.querySelector('.shell').style.width = 720 - i * 2 + 'px'
        await new Promise(requestAnimationFrame)
      }
    })
    await checkSize(page, 686)
    const after = await stats(page)
    assert(after.changes - resumed.changes <= 8, 'Backing surfaces were cleared on every resize')
    if (mode === 'worker') await slowDrag(page)
    await page.evaluate(() => view({ eco: true }))
    if (mode === 'worker') {
      await page.waitForTimeout(4500)
      const idle = await stats(page)
      await page.waitForTimeout(180)
      const sleeping = await stats(page)
      for (const k of ['fabric', 'wave'])
        assert.equal(sleeping[k], idle[k], 'Power saving did not stop idle work')
      await page.mouse.move(90, 120)
      await page.waitForTimeout(170)
      const awake = await stats(page)
      for (const k of ['fabric', 'wave']) assert(awake[k] > idle[k], 'Pointer did not wake the scene')
    } else await page.waitForTimeout(100)
    await page.evaluate(() => view({ eco: false }))
    await page.waitForTimeout(100)
    assert.equal((await stats(page)).links, before.links, 'Changing power mode recompiled the shaders')
    for (const state of ['hidden', 'paused', 'still']) {
      await page.evaluate((s) => {
        document.querySelector('.eq').style.top = s === 'hidden' ? '1050px' : ''
        view({ playing: s !== 'paused', motion: s !== 'still' })
      }, state)
      await page.waitForTimeout(100)
      const meter = await page.evaluate(() => meterReads)
      await page.waitForTimeout(165)
      assert.equal(await page.evaluate(() => meterReads), meter, 'Redundant spectrum work while ' + state)
    }
    await page.evaluate(() => view({ motion: true, playing: true }))
    await page.waitForFunction(() => snapshot('.fabric canvas') > 100)
    await recover(page)
    if (mode === 'worker') await covers(page)
    assert.deepEqual(errors, [])
    console.log(
      'PASS',
      mode,
      'glass snapshot, freeze, resize, eco, offscreen, paused, reduced motion and context recovery',
    )
  } finally {
    await page.close()
  }
}
const browser = await chromium.launch({ channel: 'chrome', headless: true, args: graphicsTestArgs })
try {
  for (const mode of ['fallback', 'worker', 'blocked', 'no-gl']) await check(browser, mode)
} finally {
  await browser.close()
}
