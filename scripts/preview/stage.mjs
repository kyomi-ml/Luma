// The film is a single camera move around a rounded, machined display.
// A real WebView recording is the emissive texture on its front face.
export async function makeStage({ logo, version, studio = false }) {
  const icon = new Image()
  icon.src = logo
  await icon.decode()
  function layer(width = 1920, height = 1080) {
    const c = document.createElement('canvas')
    c.width = width
    c.height = height
    return c
  }
  const screen = layer()
  const gl = screen.getContext('webgl2', {
    alpha: true,
    antialias: true,
    premultipliedAlpha: true,
    depth: true,
  })
  if (!gl) throw Error('WebGL 2 is required for the camera pass')
  const program = gl.createProgram()
  function shader(type, source) {
    const obj = gl.createShader(type)
    gl.shaderSource(obj, '#version 300 es\n' + source)
    gl.compileShader(obj)
    if (!gl.getShaderParameter(obj, gl.COMPILE_STATUS)) throw Error(gl.getShaderInfoLog(obj))
    gl.attachShader(program, obj)
  }
  shader(
    gl.VERTEX_SHADER,
    [
      'precision highp float;',
      'layout(location=0) in vec3 point;',
      'layout(location=1) in vec3 normal;',
      'layout(location=2) in float metal;',
      'uniform mat3 turn;',
      'uniform vec2 anchor, target;',
      'uniform float zoom;',
      'out vec3 mapped, norm;',
      'flat out float shell;',
      'void main(){',
      ' vec3 local=vec3(point.xy-anchor,point.z);',
      ' vec3 world=turn*local;',
      ' float w=1.0/zoom-world.z/2450.0;',
      ' vec2 ndc=((target-vec2(960.,540.))*w+world.xy)/vec2(960.,-540.);',
      ' gl_Position=vec4(ndc,0.6*w-0.18,w);',
      ' norm=turn*normal; mapped=point; shell=metal;',
      '}',
    ].join('\n'),
  )
  shader(
    gl.FRAGMENT_SHADER,
    [
      'precision highp float;',
      'uniform sampler2D capture;',
      'uniform vec2 extent,anchor;',
      'uniform float seconds,zoom,flare;',
      'uniform vec3 tap;',
      'in vec3 norm,mapped;',
      'flat in float shell;',
      'out vec4 color;',
      'float bell(float x){return exp(-x*x);}',
      'void main(){',
      ' vec2 uv=mapped.xy/extent;',
      ' vec3 n=normalize(norm);',
      ' float bar=uv.x+.33*uv.y+0.25*n.x+.60-2.72*fract((seconds+1.61)/4.53);',
      ' if(shell>.5){',
      '   float f=dot(n,normalize(vec3(.32,-.86,.47)));',
      '   float spec=.22+.17*cos(f*8.+mapped.z*.22)+.31*bell((f-.72)*9.);',
      '   spec+=.49*bell((mapped.z+1.)*1.1)+.33*bell((mapped.z+10.)*1.15);',
      '   spec+=.09*cos(uv.x*9.+uv.y*8.-seconds*2.)+.81*bell(bar*9.);',
      '   color=vec4(vec3(clamp(spec+flare*.6,.08,1.)),1.);return;',
      ' }',
      ' vec2 delta=(mapped.xy-anchor)*zoom;',
      ' float focus=smoothstep(1.14,2.4,zoom)*smoothstep(305.,1080.,length(delta));',
      ' vec4 texel=texture(capture,uv);',
      ' if(focus>.01)texel=mix(texel,textureLod(capture,uv,1.92),focus*.88);',
      ' vec3 rgb=texel.rgb*(1.-.24*focus);',
      ' float light=.015*bell(bar*4.)+.042*bell(bar*14.);',
      ' light+=.075*pow(abs(n.x),1.6)*max(0.,1.24-uv.y);',
      ' light+=.046*bell((bar+.055)*45.)*abs(n.y)+.5*flare;',
      ' float radius=distance(tap.xy,mapped.xy);',
      ' float hint=(1.-tap.z)*(.53*bell((radius-10.-tap.z*24.)/1.1)+.21*bell(radius/20.));',
      ' color=vec4((rgb+light+hint)*texel.a,texel.a);',
      '}',
    ].join('\n'),
  )
  gl.linkProgram(program)
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(program))
  gl.useProgram(program)
  gl.enable(gl.DEPTH_TEST)
  const uniforms = Object.fromEntries(
    ['turn', 'anchor', 'target', 'zoom', 'extent', 'seconds', 'tap', 'flare'].map((k) => [
      k,
      gl.getUniformLocation(program, k),
    ]),
  )
  const rad = Math.PI / 180
  // The bevel and the side wall each have their own normals, so grazes catch the travelling key light.
  function display(w, h, r) {
    const data = []
    const perimeter = []
    for (const [x, y, a] of [
      [r, r, 180],
      [w - r, r, 270],
      [w - r, h - r, 0],
      [r, h - r, 90],
    ]) {
      for (let j = 0; j <= 18; j++) {
        const angle = (a + (90 * j) / 18) * rad
        perimeter.push([x, y, Math.cos(angle), Math.sin(angle)])
      }
    }
    function vertex([x, y, u, v], edge, depth, tilt) {
      const theta = tilt * rad
      return [
        x + u * (r + edge),
        y + v * (r + edge),
        depth,
        u * Math.sin(theta),
        v * Math.sin(theta),
        Math.cos(theta),
        1,
      ]
    }
    const rings = [
      [0, 0, 15],
      [1.7, -0.85, 42],
      [2.5, -2, 84],
      [2.5, -9, 91],
      [1.9, -10, 106],
      [0, -11, 140],
    ]
    for (let i = 0; i < perimeter.length; i++) {
      const a = perimeter[i],
        b = perimeter[(i + 1) % perimeter.length]
      const face = ([x, y, u, v]) => [x + u * r, y + v * r, 0, 0, 0, 1, 0]
      data.push(w / 2, h / 2, 0, 0, 0, 1, 0, ...face(a), ...face(b))
      for (let k = 1; k < rings.length; k++) {
        const p = vertex(a, ...rings[k - 1]),
          q = vertex(b, ...rings[k - 1])
        const s = vertex(a, ...rings[k]),
          t = vertex(b, ...rings[k])
        data.push(...p, ...q, ...s, ...s, ...q, ...t)
      }
    }
    const vao = gl.createVertexArray()
    gl.bindVertexArray(vao)
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer())
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(data), gl.STATIC_DRAW)
    for (const i of [0, 1, 2]) {
      gl.vertexAttribPointer(i, i === 2 ? 1 : 3, gl.FLOAT, false, 28, i * 12)
      gl.enableVertexAttribArray(i)
    }
    const texture = gl.createTexture()
    gl.bindTexture(gl.TEXTURE_2D, texture)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR)
    const anisotropic = gl.getExtension('EXT_texture_filter_anisotropic')
    if (anisotropic) gl.texParameterf(gl.TEXTURE_2D, anisotropic.TEXTURE_MAX_ANISOTROPY_EXT, 4)
    return { vao, texture, count: data.length / 7, w, h }
  }
  const panel = display(1330, 875, 25)
  const mark = display(720, 720, 168)
  const artwork = layer(720, 720)
  artwork.getContext('2d').drawImage(icon, 27, 27, 970, 970, 0, 0, 720, 720)
  function upload(mesh, image) {
    gl.bindTexture(gl.TEXTURE_2D, mesh.texture)
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, image)
    gl.generateMipmap(gl.TEXTURE_2D)
  }
  upload(mark, artwork)
  const clamp = (x) => Math.max(0, Math.min(1, x))
  const smooth = (x) => clamp(x) ** 2 * (3 - 2 * clamp(x))
  const ramp = (t, a, b) => smooth((t - a) / (b - a))
  const bell = (t, center, r) => Math.exp(-(((t - center) / r) ** 2))
  // Time, point of interest in WebView pixels, projected screen position, zoom, yaw, pitch and roll.
  // Continuous piecewise cubic interpolation avoids hard changes of velocity at the marks.
  const path = [
    [0, 490, 771, 765, 496, 2.85, -31, 20, -7.2],
    [0.82, 664, 808, 961, 606, 3.56, -8, 8, 2.4],
    [1.01, 664, 808, 970, 608, 3.27, -1, 6, 2.7],
    [1.77, 665, 448, 1133, 554, 0.84, 31, -10, -3],
    [2.28, 665, 437, 1195, 536, 0.91, 18, -6, -2],
    [3.69, 665, 437, 1196, 537, 0.945, -12, 4, 1.1],
    [4.47, 1195, 419, 1238, 356, 2.6, -28, -14, 6],
    [4.84, 803, 290, 1240, 373, 2.51, -24, -10, 4],
    [5.66, 595, 208, 1075, 516, 2.25, -14, 4, 1],
    [6.18, 839, 353, 1068, 492, 2.63, -7, 7, -2.5],
    [6.38, 687, 512, 1095, 505, 2.41, -5, 6, -2],
    [7.28, 665, 437, 722, 523, 0.91, -26, 5, 2.5],
    [8.52, 665, 437, 707, 540, 0.904, 7, -3, -1.2],
    [9.3, 154, 320, 599, 470, 2.74, 30, 7, -5.7],
    [9.81, 159, 340, 631, 484, 2.69, 19, 3, -2],
    [10.47, 370, 350, 883, 514, 2.15, 10, -8, -1],
    [11.53, 665, 437, 1180, 538, 0.88, 24, -3, -2.4],
    [12.87, 665, 437, 1199, 542, 0.93, -10, 4, 1.4],
    [13.76, 1170, 528, 1076, 685, 3.32, -24, 18, 6],
    [14.1, 783, 431, 1112, 703, 2.75, -22, 13, 5],
    [14.86, 585, 312, 1131, 521, 2.26, -18, -4, 1.2],
    [15.79, 655, 493, 1110, 462, 2.56, 3, 7, -2.3],
    [16.05, 662, 603, 1105, 493, 2.29, 1, 6, -2.3],
    [17.02, 665, 437, 1175, 521, 0.892, 22, -5, -2.1],
    [17.78, 665, 437, 1184, 547, 0.925, 3, 3, 1],
    [18.47, 1130, 799, 1096, 646, 2.75, -29, 15, 4.7],
    [18.76, 849, 532, 913, 582, 1.45, -16, 11, 1],
    [19.54, 512, 222, 839, 358, 2.1, 17, -12, -4],
    [20.31, 806, 390, 970, 471, 1.85, 1, 9, 1.2],
    [20.65, 804, 510, 965, 525, 2.09, -9, 13, 3.5],
    [21.54, 665, 437, 729, 533, 0.875, -26, -4, 2],
    [22.26, 665, 437, 716, 543, 0.916, 7, 5, -2],
    [22.94, 125, 772, 640, 618, 3.04, 30, 14, -5.4],
    [23.49, 710, 417, 866, 535, 1.48, 5, 2, 0.8],
    [24.42, 789, 387, 945, 501, 2.01, -20, -6, 3],
    [24.84, 786, 358, 967, 495, 2.17, -14, -4, 2],
    [25.92, 665, 437, 1190, 526, 0.903, 20, 6, -2],
    [26.62, 665, 437, 1148, 540, 0.91, -4, -1, 1],
    [27.13, 665, 437, 960, 540, 0.53, -90, 0, 0],
  ]
  function pose(t, pathKeys) {
    if (!pathKeys && t >= 27.13) {
      const progress = ramp(t, 27.13, 27.66)
      const settle = 1 - Math.exp(-Math.max(0, t - 27.63) * 2)
      return [
        360,
        360,
        960,
        540 - 161 * progress - 22 * settle,
        0.59 - 0.247 * progress - 0.046 * settle,
        90 - 100 * progress + 11 * settle,
        7 * (1 - progress),
        0,
      ]
    }
    const keys = pathKeys || path
    if (t >= keys.at(-1)[0]) return keys.at(-1).slice(1)
    const i = Math.max(0, keys.findIndex((a) => a[0] > t) - 1)
    const a = keys[i],
      b = keys[i + 1],
      range = b[0] - a[0],
      x = clamp((t - a[0]) / range)
    return a.slice(1).map((_, k) => {
      const value = (j) => (k === 4 ? Math.log(keys[j][k + 1]) : keys[j][k + 1])
      const velocity = (j) => (value(j + 1) - value(j)) / (keys[j + 1][0] - keys[j][0])
      function tangent(j) {
        if (!j) return velocity(j)
        if (j === keys.length - 1) return velocity(j - 1)
        const left = velocity(j - 1),
          right = velocity(j)
        return left * right > 0 ? (2 * left * right) / (left + right) : 0
      }
      const result =
        value(i) +
        (value(i + 1) - value(i)) * smooth(x) +
        range * x * (1 - x) * ((1 - x) * tangent(i) - x * tangent(i + 1))
      return k === 4 ? Math.exp(result) : result
    })
  }
  const taps = [
    [0.87, 663, 808],
    [4.74, 1184, 435],
    [6.2, 906, 344],
    [9.6, 118, 348],
    [14.04, 1190, 533],
    [15.0, 529, 176],
    [15.83, 529, 176],
    [18.53, 1138, 820],
    [19.68, 443, 206],
    [20.26, 860, 204],
    [23.03, 61, 820],
  ]
  function drawPanel(t, view, model, light = 0, events = []) {
    const [u, v, x, y, zoom, yaw, pitch, roll] = view
    const a = yaw * rad,
      b = pitch * rad,
      d = roll * rad
    const ca = Math.cos(a),
      sa = Math.sin(a),
      cb = Math.cos(b),
      sb = Math.sin(b),
      cd = Math.cos(d),
      sd = Math.sin(d)
    const m = [
      ca * cd,
      ca * sd,
      -sa,
      sa * sb * cd - cb * sd,
      sa * sb * sd + cb * cd,
      ca * sb,
      sa * cb * cd + sb * sd,
      sa * cb * sd - sb * cd,
      ca * cb,
    ]
    const mesh = model || (t < 27.13 ? panel : mark)
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT)
    gl.bindVertexArray(mesh.vao)
    gl.bindTexture(gl.TEXTURE_2D, mesh.texture)
    gl.uniformMatrix3fv(uniforms.turn, false, m)
    gl.uniform2f(uniforms.anchor, u, v)
    gl.uniform2f(uniforms.target, x, y)
    gl.uniform2f(uniforms.extent, mesh.w, mesh.h)
    gl.uniform1f(uniforms.zoom, zoom)
    gl.uniform1f(uniforms.seconds, t)
    gl.uniform1f(uniforms.flare, model ? light : bell(t, 27.13, 0.14))
    const tap = (model ? events : taps).find(([time]) => t >= time && t < time + 0.38)
    gl.uniform3f(uniforms.tap, ...(tap ? [tap[1], tap[2], (t - tap[0]) / 0.38] : [0, 0, 1]))
    gl.drawArrays(gl.TRIANGLES, 0, mesh.count)
    if (gl.isContextLost()) throw Error('WebGL context lost')
  }

  if (studio) {
    // Let other edits use the same camera, rounded geometry and shader while
    // keeping their timelines independent of the legacy six-shot capture.
    window.studio = { layer, screen, display, mark, panel, icon, pose, drawPanel, upload, ramp, bell, clamp }
    return
  }

  const c = layer().getContext('2d')
  const stars = layer(2550, 1500).getContext('2d')
  const horizon = layer(2500, 1000).getContext('2d')
  function glow(ctx, x, y, r, luma) {
    const g = ctx.createRadialGradient(x, y, 0, x, y, r)
    g.addColorStop(0, 'rgba(255,255,255,' + luma + ')')
    g.addColorStop(1, '#ffffff00')
    ctx.fillStyle = g
    ctx.fillRect(x - r, y - r, r * 2, r * 2)
  }
  let seed = 5
  const rand = () => (seed = (seed * 16807) % 2147483647) / 2147483647
  stars.fillStyle = '#050505'
  stars.fillRect(0, 0, 2550, 1500)
  glow(stars, 930, 200, 880, 0.091)
  glow(stars, 1920, 932, 1020, 0.14)
  for (let n = 0; n < 1680; n++) {
    const a = rand() ** 3 * 0.68,
      r = rand() ** 5 * 1.6 + 0.7
    stars.fillStyle = 'rgba(255,255,255,' + a + ')'
    stars.fillRect(rand() * 2550, rand() * 1500, r, r)
  }
  horizon.scale(1.9, 1)
  const orbit = horizon.createRadialGradient(650, 1200, 300, 650, 1200, 1200)
  for (const [at, v] of [
    [0, '#030303'],
    [0.47, '#090909'],
    [0.54, '#181818'],
    [0.56, '#424242'],
    [0.565, '#fff'],
    [0.567, '#bcbcbc'],
    [0.575, '#5e5e5e'],
    [0.6, '#3b3b3b'],
    [0.71, '#24242488'],
    [1, '#18181800'],
  ])
    orbit.addColorStop(at, v)
  horizon.fillStyle = orbit
  horizon.fillRect(0, 0, 1400, 1000)
  function backdrop(t, view) {
    const [, , x, y, zoom, spin, pitch] = view
    const yaw = spin * (1 - ramp(t, 26.5, 27.05))
    const px = 64 * Math.sin(t * 0.43) - yaw * 0.62 - (x - 960) * 0.12,
      py = 50 * Math.cos(t * 0.56) + pitch * 1.3
    c.drawImage(stars.canvas, -290 + px, -190 + py)
    glow(c, x - 4 * yaw, y - 80, 940, 0.18)
    c.save()
    c.translate(960 + px * 1.72, 852 + py * 1.62)
    c.rotate(-0.128 + 0.13 * Math.cos(t * 0.55) + yaw * 0.0011)
    c.scale(1.18 + zoom * 0.065, 1.08 + zoom * 0.056)
    c.drawImage(horizon.canvas, -1220, -392)
    c.restore()
    c.save()
    c.translate(x, y + 345)
    c.scale(1, 0.17)
    const shade = c.createRadialGradient(0, 0, 12, 0, 0, 740)
    shade.addColorStop(0, '#000b')
    shade.addColorStop(1, '#0000')
    c.fillStyle = shade
    c.fillRect(-770, -770, 1540, 1540)
    c.restore()
  }
  function text(s, x, y, size, weight, color, limit = 460) {
    c.fillStyle = color
    c.font = weight + ' ' + size + 'px "Segoe UI Variable","Segoe UI",Arial'
    c.letterSpacing = -size * (weight >= 600 ? 0.047 : 0.018) + 'px'
    c.fillText(s, x, y, limit)
  }
  const captions = [
    [1.71, 3.86, false, 'noctlume', 'Музыкальный плеер', 'для Windows'],
    [7, 8.68, true, 'Sense', 'Соберите микс', 'на всю поездку.'],
    [11.16, 13.02, false, 'Мои файлы', 'Слушайте без сети', 'и без входа.'],
    [16.6, 17.92, false, 'Replay', 'Ваши итоги', 'в одной карточке.'],
    [21.16, 22.39, true, 'Эквалайзер', '12 полос и готовые', 'настройки звука.'],
    [25.55, 26.84, false, 'Винил', 'Следите за иглой', 'в ритме записи.'],
  ]
  function titles(t) {
    const i = captions.findIndex(([a, b]) => t >= a && t < b)
    if (i >= 0) {
      const [a, b, right, title, first, second] = captions[i]
      const fade = ramp(t, a, a + 0.27) * (1 - ramp(t, b - 0.18, b))
      const offset = (1 - ramp(t, a, a + 0.38)) * 42 + ramp(t, b - 0.22, b) * 34
      c.save()
      c.translate((right ? 1432 : 74) + offset * (right ? 1 : -1), offset * 0.5)
      c.globalAlpha = fade
      const silver = c.createLinearGradient(0, 441, 0, 541)
      silver.addColorStop(0, '#fff')
      silver.addColorStop(1, '#bababa')
      if (i === 0) c.drawImage(icon, -2, 274, 130, 130)
      text(title, 0, 518, i ? 76 : 94, 700, silver, 410)
      c.globalAlpha = fade * ramp(t, a + 0.04, a + 0.29)
      text(first, 4, 595, 34, 450, '#eee', 402)
      text(second, 4, 640, 34, 450, '#c7c7c7', 402)
      c.restore()
    }
    const burst = bell(t, 27.14, 0.136)
    if (burst > 0.001) {
      glow(c, 960, 540, 532, burst * 0.45)
      c.save()
      c.translate(960, 540)
      c.scale(0.032, 1.23)
      glow(c, 0, 0, 606, burst)
      c.restore()
    }
    if (t >= 27.27) {
      const fade = ramp(t, 27.27, 27.86)
      const float = 1 - Math.exp(-(t - 27.27) * 1.3)
      c.save()
      c.textAlign = 'center'
      c.translate(960, 609 + (1 - fade) * 62 + (1 - float) * 23)
      c.scale(1.04 - float * 0.04, 1.04 - float * 0.04)
      c.globalAlpha = fade
      const final = c.createLinearGradient(-360, 0, 360, 0)
      const shinethrough = ramp(t, 27.49, 29.52)
      final.addColorStop(0, '#ccc')
      final.addColorStop(0.04 + 0.89 * shinethrough, '#fff')
      final.addColorStop(1, '#bbb')
      text('noctlume', 0, 0, 135, 700, final, 800)
      c.globalAlpha = ramp(t, 27.65, 28.27)
      text('Windows   ·   ' + version, 0, 94, 37, 500, '#ccc', 760)
      c.restore()
    }
  }
  window.draw = async ({ image, t }) => {
    if (t < 27.13) {
      const frame = new Image()
      frame.src = image
      await frame.decode()
      if (frame.width !== panel.w || frame.height !== panel.h) throw Error('Unexpected WebView dimensions')
      upload(panel, frame)
    }
    const view = pose(t)
    backdrop(t, view)
    if (t < 26.85) titles(t)
    drawPanel(t, view)
    c.drawImage(screen, 0, 0)
    if (t >= 26.85) titles(t)
    return c.canvas.toDataURL('image/jpeg', 0.955)
  }
}
