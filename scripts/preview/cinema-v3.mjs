// UI positions are CSS pixels. Camera poses contain time, focus x/y, output
// x/y, scale, yaw, pitch and roll. The stage projects actual bevelled solids.
export async function setupCinema({ assets, series }) {
  const { layer, screen, display, mark, panel, pose, drawPanel, upload, ramp, bell } = window.studio
  const c = layer().getContext('2d', { alpha: false })
  const textures = { logo: mark, moving: panel }
  async function decode(src) {
    const img = new Image()
    img.src = src
    await img.decode()
    return img
  }
  for (const [name, data] of Object.entries(assets)) {
    const img = await decode(data)
    if (name.startsWith('art')) textures[name] = display(480, 480, 30)
    else if (name === 'card') textures[name] = display(394, 492, 15)
    else textures[name] = display(1330, 875, 25)
    upload(textures[name], img)
    if (name === 'sense' || name === 'peq') {
      const [x, y, w, h] = name === 'sense' ? [326, 54, 678, 767] : [319, 128, 938, 584]
      const cut = layer(w * 2, h * 2)
      cut.getContext('2d').drawImage(img, -x * 2, -y * 2)
      const mesh = (textures[name + 'Crop'] = display(w, h, 22))
      upload(mesh, cut)
    }
  }

  function halo(ctx, x, y, w, h, white, opacity) {
    ctx.save()
    ctx.translate(x, y)
    ctx.scale(w, h)
    const glow = ctx.createRadialGradient(0, 0, 0, 0, 0, 1)
    const rgb = white ? '255,255,255' : '0,0,0'
    glow.addColorStop(0, 'rgba(' + rgb + ',' + opacity + ')')
    glow.addColorStop(1, 'rgba(' + rgb + ',0)')
    ctx.fillStyle = glow
    ctx.fillRect(-1, -1, 2, 2)
    ctx.restore()
  }

  // A continuous ribbon of silver filaments passes behind the UI. Draw at
  // production resolution once, then track the camera with two depth planes.
  const silk = layer(3000, 1640).getContext('2d')
  for (let i = 0; i < 190; i++) {
    const p = i / 190
    const luma = Math.min(1, 0.075 + 0.66 * bell(p, 0.83, 0.09) + 0.13 * bell(p, 0.18, 0.07))
    const gradient = silk.createLinearGradient(235, 0, 2600, 0)
    for (const [at, light] of [
      [0, 0.4],
      [0.16, 1],
      [0.27, 0.1],
      [0.33, 0.75],
      [0.56, 0.04],
      [0.73, 1],
      [0.82, 0.1],
      [1, 0.7],
    ]) {
      gradient.addColorStop(at, 'rgba(250,250,250,' + light * luma + ')')
    }
    silk.strokeStyle = gradient
    silk.lineWidth = i % 5 === 0 ? 1.8 : 1
    silk.beginPath()
    silk.moveTo(0, 1070 - p * 350)
    silk.bezierCurveTo(470 + p * 260, -280 + p * 1540, 740 + p * 160, 1400 - p * 300, 1450, 820 + p * 260)
    silk.bezierCurveTo(2230 - p * 420, 270 + p * 1520, 2190 + p * 620, 1760 - p * 2100, 3000, 710 - p * 290)
    silk.stroke()
  }
  function background(t) {
    c.fillStyle = '#090909'
    c.fillRect(0, 0, 1920, 1080)
    const drift = Math.sin(t * 0.61)
    halo(c, 1070 + 410 * drift, 160, 1190, 710, true, 0.195)
    halo(c, 540 - 230 * drift, 860, 1100, 620, true, 0.1)
    c.save()
    c.globalAlpha = 0.58 + 0.11 * Math.cos(t * 1.6)
    c.translate(960, 445)
    c.rotate(-0.08 + 0.18 * Math.cos(t * 0.56))
    c.drawImage(silk.canvas, -1510 + drift * 210, -792 + 85 * Math.sin(t * 0.95))
    c.globalAlpha = 0.19
    c.scale(-1, -1)
    c.drawImage(silk.canvas, -1560 - drift * 130, -941 + 146 * Math.cos(t * 0.55))
    c.restore()
    halo(c, 960, 1020, 960, 90, false, 0.9)
  }

  function type(str, x, y, size, weight, style, spacing = 0, limit = 850) {
    c.fillStyle = style
    c.font = weight + ' ' + size + 'px "Segoe UI Variable","Segoe UI",sans-serif'
    c.letterSpacing = spacing + 'px'
    c.fillText(str, x, y, limit)
  }
  function foil(x, y, n) {
    const g = c.createLinearGradient(x, y - n, x + n * 0.15, y + 12)
    g.addColorStop(0, '#bdbdbd')
    g.addColorStop(0.36, '#fff')
    g.addColorStop(0.69, '#e3e3e3')
    g.addColorStop(1, '#979797')
    return g
  }
  function title(t, a, b, x, tag, label, body, sub) {
    if (t <= a || t >= b) return
    const show = ramp(t, a, a + 0.34),
      exit = ramp(t, b - 0.22, b)
    const right = x > 950
    c.save()
    c.translate(x + (right ? 1 : -1) * 57 * (1 - show + exit), 480 + 32 * (1 - show))
    c.globalAlpha = show * (1 - exit)
    type(tag, 3, -73, 22, 650, '#c7c7c7', 4)
    type(label, -3, 40, 107, 700, foil(0, 40, 107), -5.8, 486)
    c.globalAlpha = ramp(t, a + 0.09, a + 0.42) * (1 - exit)
    type(body, 1, 128 + 12 * (1 - show), 39, 500, '#fff', -0.7, 485)
    type(sub, 1, 179 + 12 * (1 - show), 39, 450, '#d7d7d7', -0.7, 485)
    c.restore()
  }
  const taps = [
    [2.17, 662, 807],
    [6.96, 911, 447],
    [14.72, 355, 425],
  ]
  function plate(t, key, view, { opacity = 1, glow = 0, clicks = false } = {}) {
    if (opacity <= 0.001) return
    drawPanel(t, view, textures[key], glow, clicks ? taps : [])
    c.globalAlpha = Math.min(1, opacity)
    c.drawImage(screen, 0, 0)
    c.globalAlpha = 1
  }
  const onAxis = (x, y, z, ry = 0, rx = 0, rz = 0) => [665, 437.5, x, y, z, ry, rx, rz]
  const lerp = (a, b, f) => a + (b - a) * f
  const move = (a, b, f) => a.map((v, i) => lerp(v, b[i], f))
  function opening(t) {
    // Six full-depth record sleeves arc out around the emblem on the swell.
    const launch = ramp(t, 1.34, 2)
    for (let i = 2; i >= 0; i--) {
      for (const d of [-1, 1]) {
        const f = ramp(t, 0.05 + i * 0.13, 0.94 + i * 0.09)
        const x = 960 + d * ((320 + i * 228) * f + 970 * launch)
        const y = 520 + 58 * i + 42 * Math.sin(t * 3 + i) - launch * 150
        plate(
          t,
          'art' + [0, 1, 5, 4, 3, 2][2 * i + Number(d > 0)],
          [240, 240, x, y, 0.53 + f * 0.23 + launch * 0.4, -d * (28 + i * 9 + launch * 31), -9, d * (i * 4 + 4)],
          { opacity: f * 0.92 * (1 - launch) },
        )
      }
    }
    plate(
      t,
      'logo',
      pose(t, [
        [0, 360, 360, 960, 538, 1.22, 67, 13, -21],
        [0.52, 360, 360, 960, 510, 0.764, 18, -7, -5],
        [1.32, 360, 360, 960, 542, 0.704, -13, 4, 2],
        [1.67, 360, 360, 960, 535, 0.74, -42, 7, 5],
        [2, 360, 360, 960, 540, 0.95, -90, 0, 0],
      ]),
      { glow: bell(t, 1.95, 0.07) * 0.8 },
    )
  }
  function intro(t) {
    plate(
      t,
      t < 2.18 ? 'start' : 'home',
      pose(t, [
        [2, 662, 807, 964, 533, 4.35, -29, 10, 7],
        [2.28, 662, 807, 960, 543, 3.54, -8, 3, 1],
        [2.88, 665, 439, 1257, 530, 0.849, 28, -6, -3],
        [3.95, 665, 437, 1242, 531, 0.935, -7, 4, 1.5],
        [4.23, 665, 437, 1227, 547, 0.928, -17, 6, 2.4],
        [4.83, 492, 518, 860, 552, 2.22, 20, -7, -4],
        [5.53, 921, 518, 968, 543, 2.58, -21, 6, 2],
        [6, 1124, 498, 750, 539, 3.14, -46, 12, 8],
      ]),
      { clicks: true, glow: bell(t, 2, 0.07) * 0.33, opacity: 1 - 0.73 * ramp(t, 4.73, 5.48) },
    )
    title(t, 2.56, 4.34, 91, 'WINDOWS    /    ' + series, 'noctlume', 'Ваша музыка', 'на одном экране.')
    for (let i = 5; i >= 0; i--) {
      const a = 4.32 + i * 0.183
      const f = ramp(t, a, a + 0.35)
      if (f === 0) continue
      const z = ramp(t, 5.69, 6)
      const x = 1100 + 3275 * (a + 0.49 - t)
      const y = 546 + (x - 960) * 0.103 - z * 208
      plate(t, 'art' + i, [240, 240, x, y, 0.76 + f * 0.35 + z * 0.72, (x - 960) / 36, 10 - f * 15, 6 - z * 13], {
        opacity: f * (1 - z),
      })
    }
  }
  function sense(t) {
    if (t < 7.02) {
      plate(
        t,
        'prompt',
        pose(t, [
          [6, 662, 446, 870, 575, 1.45, 34, 11, -7],
          [6.43, 643, 407, 962, 489, 2.13, 13, 5, -2],
          [7.03, 717, 447, 954, 545, 2.07, -8, -4, 1.7],
        ]),
        { clicks: true },
      )
      return
    }
    const lift = ramp(t, 7.88, 8.52)
    const base = pose(t, [
      [7.02, 665, 484, 960, 544, 2.02, -8, -4, 1.7],
      [7.66, 661, 555, 953, 527, 2.24, 2, 7, -1],
      [7.91, 665, 556, 955, 520, 2.12, 0, 0, 0],
      [8.52, 665, 438, 1284, 540, 0.736, 30, -6, -2],
      [9.58, 665, 438, 1208, 540, 0.758, 16, 5, 1],
      [10, 665, 438, 508, 485, 0.806, 57, -4, -6],
    ])
    plate(t, 'sense', base, { opacity: 1 - 0.63 * lift })
    if (lift > 0) {
      const view = [base[0] - 326, base[1] - 54, ...base.slice(2)]
      const end = pose(t, [
        [7.88, 339, 383, 1017, 538, 1.1, 7, 0, 0],
        [8.53, 339, 383, 1135, 535, 1.147, -12, 4, 2.8],
        [9.62, 339, 383, 1122, 534, 1.175, 9, -4, -1.7],
        [10, 339, 383, 441, 552, 1.21, 62, 7, -7],
      ])
      plate(t, 'senseCrop', move(view, end, lift), { opacity: ramp(t, 7.88, 8) })
    }
    title(t, 8.04, 9.91, 100, 'ПОДБОРКИ', 'Sense', 'Микс на 30 минут', 'из ваших файлов.')
  }
  function eq(t) {
    if (t < 10.67) {
      plate(
        t,
        'eq',
        pose(t, [
          [10, 390, 500, 1050, 507, 2.04, 38, 12, -7],
          [10.33, 685, 554, 998, 546, 2.42, 14, 9, -2],
          [10.67, 941, 617, 1043, 551, 2.33, -12, 3, 1.2],
        ]),
      )
      return
    }
    const lift = ramp(t, 11.98, 12.58)
    const view = pose(t, [
      [10.67, 800, 312, 970, 520, 2.09, -12, 3, 1.2],
      [11.23, 904, 322, 962, 452, 2.66, -17, 9, 4],
      [11.93, 799, 362, 949, 435, 1.94, 1, -1, 0],
      [12.58, 665, 437, 721, 535, 0.832, -24, 7, 2],
      [13.66, 665, 437, 733, 531, 0.85, 5, -5, -0.4],
      [14, 665, 437, 695, 478, 0.94, 28, -6, -3],
    ])
    plate(t, t < 11.98 ? 'moving' : 'peq', view, { opacity: 1 - 0.69 * lift })
    if (lift > 0) {
      const target = pose(t, [
        [11.98, 469, 292, 772, 537, 1.23, 4, 0, 0],
        [12.57, 469, 292, 705, 521, 1.276, 17, -4, -2],
        [13.68, 469, 292, 702, 543, 1.24, -11, 5, 1],
        [14, 469, 218, 864, 534, 1.75, -19, 8, 2],
      ])
      const start = [view[0] - 319, view[1] - 128, ...view.slice(2)]
      plate(t, 'peqCrop', move(start, target, lift), { opacity: ramp(t, 11.98, 12.09) })
    }
    title(t, 12.17, 13.98, 1376, 'ЭКВАЛАЙЗЕР', 'PEQ', 'Настройте частоту,', 'усиление и ширину.')
  }
  function replay(t) {
    if (t < 14.84) {
      plate(
        t,
        'week',
        pose(t, [
          [14, 1053, 430, 988, 501, 2.81, -18, 8, 2],
          [14.32, 964, 390, 954, 529, 2.42, -7, 3, 0],
          [14.84, 452, 401, 968, 520, 2.06, 20, -5, -3],
        ]),
        { clicks: true },
      )
      return
    }
    const lift = ramp(t, 15.4, 16.33)
    const base = pose(t, [
      [14.84, 665, 449, 936, 532, 1.046, 20, -5, -3],
      [15.4, 665, 462, 960, 535, 1.326, 0, 0, 0],
      [16.38, 665, 462, 770, 529, 0.735, -21, 6, 1],
      [17.71, 665, 462, 747, 533, 0.776, -9, -5, -1],
      [18, 665, 462, 746, 534, 0.689, -22, 3, 4],
    ])
    plate(t, 'replay', base, { opacity: 1 - lift * 0.77 })
    const liftView = pose(t, [
      [15.4, 197, 246, 960, 535, 1.326, 0, 0, 0],
      [16.29, 197, 246, 678, 524, 1.794, 19, -6, -5],
      [17.68, 197, 246, 652, 534, 1.816, -8, 5, 2],
      [18, 197, 246, 551, 567, 1.732, -47, 8, -9],
    ])
    if (lift > 0) plate(t, 'card', liftView, { opacity: ramp(t, 15.4, 15.53) })
    title(t, 15.93, 17.92, 1231, 'СТАТИСТИКА', 'Replay', 'Сохраните итоги', 'недели в PNG.')
  }
  function vinyl(t) {
    plate(
      t,
      'moving',
      pose(t, [
        [18, 921, 329, 959, 528, 4.65, -19, 22, 12],
        [18.77, 859, 359, 921, 544, 3.88, -9, 16, 3],
        [19.64, 742, 345, 969, 538, 2.47, 11, 1, -4],
        [20.21, 665, 437, 1232, 539, 0.914, 24, -7, -3],
        [21.54, 665, 437, 1248, 531, 0.909, -13, 5, 2],
        [22, 742, 344, 960, 545, 3.65, -6, 2, 0],
      ]),
    )
    title(t, 19.84, 21.72, 90, 'РЕЖИМ ПРОСМОТРА', 'Винил', 'Чёрный, графит', 'или серебро.')
  }
  function finale(t) {
    const fan = ramp(t, 22, 22.72) * (1 - ramp(t, 25.47, 26.24))
    const close = ramp(t, 26.86, 27.75)
    for (const [d, key] of [
      [-1, 'peq'],
      [1, 'week'],
    ]) {
      const x = 960 + d * (490 + 247 * fan)
      plate(t, key, onAxis(x, 505 + 50 * d, 0.663 + fan * 0.042, -d * (50 - 21 * fan), -7, 5 * d), {
        opacity: fan * 0.77,
      })
    }
    const first = pose(t, [
      [22, 740, 344, 960, 544, 2.33, -4, 4, 0],
      [22.68, 664, 437, 958, 495, 0.807, 14, -4, -1],
      [23.49, 665, 437, 956, 481, 0.853, -14, 5, 1],
      [24, 665, 437, 960, 485, 0.81, -90, 0, 0],
      [24.42, 665, 437, 961, 494, 0.852, 21, 5, -1.8],
      [25.39, 665, 437, 958, 506, 0.882, -11, -4, 1.3],
      [26.13, 665, 437, 962, 535, 1.037, 16, -4, -1.2],
      [26.85, 665, 437, 962, 532, 1.047, -8, 3, 1.1],
      [27.75, 665, 437, 960, 460, 0.48, -90, 0, 0],
    ])
    if (t >= 24 && t < 24.42) first[5] = 90 - 69 * ramp(t, 24, 24.42)
    if (t < 27.75) plate(t, t < 24 ? 'files' : 'home', first, { glow: bell(t, 24, 0.074) * 0.6 + close * 0.15 })
    if (t < 26) {
      c.save()
      c.textAlign = 'center'
      const f = ramp(t, 22.45, 22.91) * (1 - ramp(t, 23.53, 23.94))
      c.globalAlpha = f
      type('Слушайте без сети и без входа.', 960, 983 + 28 * (1 - f), 51, 600, foil(960, 983, 51), -1.6, 1200)
      c.restore()
    }
    if (t >= 27.75) {
      const f = ramp(t, 27.75, 28.28)
      const drift = Math.exp(-(t - 27.75) * 1.45)
      plate(t, 'logo', [
        360,
        360,
        960,
        309 + 134 * drift,
        0.32 + 0.14 * drift,
        90 - 103 * f + 14 * (1 - drift),
        -6 * drift,
        0,
      ])
      c.save()
      c.textAlign = 'center'
      c.globalAlpha = ramp(t, 27.86, 28.22)
      type('noctlume ' + series, 960, 636 + 41 * (1 - f), 161, 700, foil(960, 638, 161), -9, 1270)
      c.globalAlpha = ramp(t, 28.02, 28.43)
      type('Windows x64     /     MSI', 960, 749, 41, 500, '#e5e5e5', 0.25)
      c.globalAlpha = ramp(t, 28.13, 28.52)
      type('github.com/kyomi-ml/noctlume', 960, 837, 34, 480, '#ccc', 0.4)
      c.restore()
    }
  }
  window.frame = async (frame, image) => {
    const t = frame / 30
    if (image) upload(panel, await decode(image))
    background(t)
    if (t < 2) opening(t)
    else if (t < 6) intro(t)
    else if (t < 10) sense(t)
    else if (t < 14) eq(t)
    else if (t < 18) replay(t)
    else if (t < 22) vinyl(t)
    else finale(t)
    for (const cut of [2, 6, 10, 14, 18, 22, 24, 27.75]) {
      const power = bell(t, cut, 0.068)
      if (power > 0.01) {
        halo(c, 960, 540, 770, 791, true, power * 0.19)
        halo(c, 960, 540, 13, 934, true, power * (cut === 27.75 ? 0.92 : 0.18))
      }
    }
    return c.canvas.toDataURL('image/jpeg', 0.965)
  }
}
