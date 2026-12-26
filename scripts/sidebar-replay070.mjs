// From the project root: node scripts/sidebar-replay070.mjs before after
import { copyFileSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'

const names = process.argv.slice(2)
if (names.length !== 2 || names.some((name) => !/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}$/.test(name))) {
  throw Error('Укажите имена двух папок замеров, например before after')
}
const root = realpathSync('.cache/qa070')
const out = resolve('docs/0.7.0')
const captures = names.map((name, i) => {
  const dir = realpathSync(join(root, name))
  const source = realpathSync(join(dir, 'frames.png'))
  const trace = realpathSync(join(dir, 'trace.json'))
  if (dirname(dir) !== root || dirname(source) !== dir || dirname(trace) !== dir)
    throw Error('Ожидались файлы в папке замеров')
  const { box, luma } = JSON.parse(readFileSync(trace, 'utf8'))
  // Match check-sidebar070.mjs, including the 20 px annotation gutter between rows.
  const w = Math.ceil(box.width) + 12
  const h = Math.ceil(box.height) + 16
  const times = luma.map(([ms]) => ms)
  const png = readFileSync(source)
  if (
    !times.length ||
    times.some((t, j) => !Number.isSafeInteger(t) || (j > 0 && t < times[j - 1])) ||
    png.readUInt32BE(16) !== 6 * w ||
    png.readUInt32BE(20) !== Math.ceil(times.length / 6) * (h + 20)
  )
    throw Error('Проверьте размеры листа и время кадров в ' + name)
  return { source, file: i ? 'sidebar-after.png' : 'sidebar-before.png', w, h, times }
})

const html = `<!doctype html>
<html lang="ru">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>noctlume · Главная → Мои файлы</title>
<style>
  * { box-sizing:border-box }
  body { margin:0; color-scheme:dark; color:#f7f7f7; background:radial-gradient(ellipse at top,#252525,#090909 72%);
    font:15px/1.45 system-ui,sans-serif; min-height:100vh; display:grid; place-items:center }
  main { width:min(94vw,512px); padding:24px 0 }
  header, .bar { display:flex; align-items:center; justify-content:space-between; gap:8px; flex-wrap:wrap }
  h1 { margin:0; font-size:clamp(18px,4vw,25px); letter-spacing:-.03em; font-weight:600 }
  output, small { font-variant-numeric:tabular-nums }
  section { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); gap:12px; margin:22px 0 10px }
  figure { margin:0; display:grid; justify-items:center; align-content:start; gap:8px; font-size:14px }
  canvas { max-width:100%; height:auto; border-radius:14px; outline:1px solid #ffffff18 }
  p, small { color:#bdbdbd; font-size:13px }
  p { margin:16px 0 0 }
  input { width:100%; margin:0 0 10px; height:32px; accent-color:#eee; cursor:ew-resize }
  button, select { font:inherit; font-size:14px; cursor:pointer; padding:0 14px; min-height:40px;
    background:#222; color:white; border:1px solid #444; border-radius:24px }
  button:first-child { min-width:144px; background:linear-gradient(#fff,#cfcfcf); color:#101010; font-weight:600 }
  button:hover, select:hover { border-color:white }
  button:active { opacity:.8 }
  :focus-visible { outline:2px solid white; outline-offset:3px }
  @media(max-width:380px) { button,select { padding:0 8px } button:first-child { min-width:122px } }
</style>
<main>
  <header><h1>Главная → Мои файлы</h1><output></output></header>
  <section>
    ${captures.map(({file,w,h},i) => `<figure>
      <figcaption>${i ? 'После' : 'До исправления'}</figcaption>
      <canvas width="${w}" height="${h}" data-src="${file}"></canvas>
      <small></small>
    </figure>`).join('\n    ')}
  </section>
  <input type="range" aria-label="Время от нажатия" step="1" disabled>
  <div class="bar">
    <button id="play" disabled>Воспроизвести</button>
    <button id="restart" disabled>Снова</button>
    <select aria-label="Скорость воспроизведения"><option value="1">1×</option><option value="0.25">0,25×</option></select>
  </div>
  <p>0 мс — нажатие мыши. Под каждой записью указано время кадра. За пределами её длительности виден первый или последний кадр. Стрелки на шкале переключают кадры.</p>
  <p role="alert"></p>
</main>
<script>
  const stamps = ${JSON.stringify(captures.map(({times}) => times))}
  const timeline = [...new Set(stamps.flat())].sort((a,b) => a-b)
  const first = timeline[0], last = timeline.at(-1)
  const slider = document.querySelector('input'), output = document.querySelector('output')
  const play = document.querySelector('#play'), restart = document.querySelector('#restart')
  const speed = document.querySelector('select')
  slider.min = first
  slider.max = last
  const panels = Array.from(document.querySelectorAll('canvas'), (canvas,i) => {
    const image = new Image()
    image.src = canvas.dataset.src
    const ctx = canvas.getContext('2d')
    const {width:w, height:h} = canvas
    const times = stamps[i]
    let frame = -1
    function show(ms) {
      const next = Math.max(0, times.findLastIndex(t => t <= ms))
      if (frame === next) return
      frame = next
      ctx.drawImage(image, (frame % 6)*w, Math.floor(frame/6)*(h+20), w,h, 0,0,w,h)
      canvas.nextElementSibling.textContent = times[frame] + ' мс'
    }
    return {ready:image.decode(),show}
  })
  let time = first, previous = 0, animation = 0
  function seek(t) {
    time = Math.min(t,last)
    slider.value = Math.floor(time)
    output.value = slider.value + ' мс'
    for (const panel of panels) panel.show(time)
  }
  function pause() {
    cancelAnimationFrame(animation)
    animation = 0
    play.textContent = 'Воспроизвести'
  }
  function tick() {
    const now = performance.now()
    seek(time + (now-previous)*Number(speed.value))
    previous = now
    if (time >= last) pause()
    else animation = requestAnimationFrame(tick)
  }
  function start() {
    if (time >= last) seek(first)
    previous = performance.now()
    animation = requestAnimationFrame(tick)
    play.textContent = 'Пауза'
  }
  play.onclick = () => animation ? pause() : start()
  restart.onclick = () => { pause(); seek(first); start() }
  slider.oninput = () => { pause(); seek(slider.valueAsNumber) }
  slider.onkeydown = event => {
    if (!['ArrowLeft','ArrowRight'].includes(event.key)) return
    event.preventDefault()
    pause()
    seek(event.key === 'ArrowLeft'
      ? timeline.findLast(t => t < time) ?? first
      : timeline.find(t => t > time) ?? last)
  }
  document.onvisibilitychange = () => { if (document.hidden) pause() }
  Promise.all(panels.map(panel => panel.ready)).then(() => {
    seek(first)
    slider.disabled = play.disabled = restart.disabled = false
  }).catch(() => {
    document.querySelector('[role=alert]').textContent = 'Не удалось прочитать кадры. Проверьте, что оба файла PNG лежат рядом с этой страницей.'
  })
</script>
</html>
`
mkdirSync(out, { recursive: true })
for (const { source, file } of captures) copyFileSync(source, join(out, file))
writeFileSync(join(out, 'sidebar.html'), html)
