// Render live WebView frames at their original timestamps. The artwork and captions sit outside the window.
export async function makeStage({ logo, version }) {
  const icon = new Image()
  icon.src = logo
  await icon.decode()
  const layer = () => {
    const canvas = document.createElement('canvas')
    canvas.width = 1920
    canvas.height = 1080
    return canvas.getContext('2d')
  }
  const c = layer(),
    plate = layer()
  const x = 520,
    y = 102,
    w = 1330,
    h = 875
  const sceneText = [
    null,
    ['Своя', 'главная', 'Выбирайте разделы', 'и меняйте их порядок.'],
    ['Локальная', 'музыка', 'Слушайте файлы с ПК', 'без входа и интернета.'],
    ['Очередь', 'под рукой', 'Выберите, что', 'сыграет дальше.'],
    ['Настройка', 'звука', '12 полос эквалайзера', 'и готовые пресеты.'],
    ['Крупным', 'планом', 'Откройте трек, чтобы', 'рассмотреть обложку.'],
  ]
  const gradient = (source, colors) => {
    colors.forEach((v, n) => source.addColorStop(n / (colors.length - 1), v))
    return source
  }
  const glow = (target, x, y, r, color) => {
    target.fillStyle = gradient(target.createRadialGradient(x, y, 0, x, y, r), [color, 'rgba(0,0,0,0)'])
    target.fillRect(x - r, y - r, 2 * r, 2 * r)
  }
  const rim = (ctx, radius = 26) => {
    ctx.beginPath()
    ctx.roundRect(x - 0.5, y - 0.5, w + 1, h + 1, radius)
  }
  plate.fillStyle = '#050505'
  plate.fillRect(0, 0, 1920, 1080)
  glow(plate, 1000, 30, 1180, '#383838')
  glow(plate, 1650, 982, 795, '#555')
  glow(plate, 275, 225, 475, '#2b2b2b')
  let seed = 5
  const rand = () => (seed = (seed * 16807) % 2147483647) / 2147483647
  for (let n = 0; n < 1700; n++) {
    const a = rand() ** 3 * 0.62,
      r = rand() ** 4 * 1.6 + 0.55
    plate.fillStyle = 'rgba(255,255,255,' + a + ')'
    plate.fillRect(rand() * 1920, rand() * 1080, r, r)
  }
  // Orbital rim around the silver graphite horizon.
  plate.save()
  plate.translate(370, 1630)
  plate.rotate(-0.27)
  plate.scale(1.48, 1)
  const orbit = plate.createRadialGradient(0, 0, 710, 0, 0, 976)
  ;[
    [0, '#040404'],
    [0.32, '#181818'],
    [0.36, '#333'],
    [0.373, '#aaa'],
    [0.377, '#fafafa'],
    [0.381, '#777'],
    [0.4, '#474747'],
    [0.49, '#292929'],
    [1, '#10101000'],
  ].forEach(([v, f]) => orbit.addColorStop(v, f))
  plate.fillStyle = orbit
  plate.fillRect(-1200, -1300, 2600, 1300)
  plate.restore()
  glow(plate, 393, 761, 320, '#fff2')
  plate.save()
  rim(plate)
  plate.fillStyle = '#000'
  plate.shadowColor = '#000d'
  plate.shadowOffsetY = 35
  plate.shadowBlur = 80
  plate.fill()
  plate.restore()
  plate.lineWidth = 2
  plate.strokeStyle = gradient(plate.createLinearGradient(x, y, x + w, y + h), [
    '#aaa',
    '#444',
    '#222',
    '#999',
  ])
  plate.stroke()
  const text = (s, X, Y, size, weight = 500, color = '#eee', tracking = 0, limit = 400) => {
    c.font = weight + ' ' + size + 'px "Segoe UI Variable", "Segoe UI", Arial'
    c.fillStyle = color
    c.letterSpacing = tracking + 'px'
    c.fillText(s, X, Y, limit)
  }
  const clamp = (v) => Math.min(1, Math.max(0, v))
  const ease = (v) => 1 - (1 - clamp(v)) ** 4
  const brand = () => {
    const silver = gradient(c.createLinearGradient(0, 405, 0, 518), ['#fff', '#e7e7e7', '#a1a1a1'])
    text('noctlume', 66, 485, 93, 700, silver, -4, 406)
    text('Музыкальный плеер', 72, 558, 34, 500, '#eee', -0.5)
    text('для Windows', 72, 603, 34, 500, '#ccc', -0.5)
    if (version === '1.0.0') text(version, 74, 683, 23, 600, '#bbb', 3)
  }
  window.draw = async ({ image, scene, t, d, hero, tail }) => {
    const frame = new Image()
    frame.src = image
    await frame.decode()
    if (frame.width !== w || frame.height !== h)
      throw Error('Unexpected WebView dimensions ' + frame.width + ' × ' + frame.height)
    c.drawImage(plate.canvas, 0, 0)
    c.save()
    rim(c)
    c.clip()
    c.drawImage(frame, x, y)
    c.restore()
    c.save()
    const progress = ease((t + 0.03) / 0.58)
    const opacity = hero || tail > 0 || scene === 5 ? 1 : clamp((d - t) / 0.25)
    c.globalAlpha = opacity
    c.translate(0, (hero ? 0 : 1 - progress) * 19)
    if (!scene) {
      c.drawImage(icon, 65, 257, 125, 125)
      brand()
    } else {
      c.globalAlpha *= progress
      c.drawImage(icon, 68, 124, 75, 75)
      text('noctlume', 157, 176, 40, 700, '#eee', -2)
      const [a, b, l, m] = sceneText[scene]
      text(a, 67, 449, 72, 700, '#f8f8f8', -2.7)
      text(b, 67, 523, 72, 700, '#ddd', -2.7)
      text(l, 72, 603, 31, 400, '#ccc', -0.4)
      text(m, 72, 648, 31, 400, '#ccc', -0.4)
    }
    c.restore()
    if (!hero) {
      for (let j = 0; j < 6; j++) {
        const xpos = 74 + j * 61
        c.fillStyle = '#ffffff38'
        c.fillRect(xpos, 951, 50, 3)
        c.fillStyle = '#eee'
        c.fillRect(xpos, 951, 50 * clamp(scene - j + t / d), 3)
      }
    }
    if (tail > 0) {
      const f = clamp(tail / 0.55)
      c.save()
      c.globalAlpha = f
      c.fillStyle = '#080808'
      c.fillRect(0, 0, 1920, 1080)
      glow(c, 960, 375, 825, '#3f3f3f')
      c.restore()
      c.save()
      c.globalAlpha = ease((tail - 0.15) / 0.73)
      c.translate(960, 545 + 32 * (1 - c.globalAlpha))
      c.drawImage(icon, -102, -283, 204, 204)
      c.textAlign = 'center'
      text('noctlume', 0, 55, 125, 700, '#f1f1f1', -6, 780)
      text('Windows' + (version === '1.0.0' ? '   ·   ' + version : ''), 0, 146, 38, 500, '#bdbdbd', 1, 780)
      c.restore()
    }
    return hero ? c.canvas.toDataURL() : c.canvas.toDataURL('image/jpeg', 0.965)
  }
}
