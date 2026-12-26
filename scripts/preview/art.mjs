// Original monochrome sleeve art, drawn from geometry, gradients and seeded noise.
export function sleeves() {
  let seed = 12
  const rand = () => (seed = (seed * 16807) % 2147483647) / 2147483647
  return Array.from({ length: 12 }, (_, i) => {
    const canvas = document.createElement('canvas')
    canvas.width = canvas.height = 480
    const c = canvas.getContext('2d')
    const fill = (v) => {
      c.fillStyle = v
      c.fillRect(0, 0, 480, 480)
    }
    const circle = (x, y, r, v) => {
      c.fillStyle = v
      c.beginPath()
      c.arc(x, y, r, 0, Math.PI * 2)
      c.fill()
    }
    const grad = (g, ...colors) => {
      colors.forEach((v, n) => g.addColorStop(n / (colors.length - 1), v))
      return g
    }
    const radial = (x, y, r, ...stops) => grad(c.createRadialGradient(x, y, 0, x, y, r), ...stops)
    fill('#090909')
    if (i % 3 === 0) {
      const x = [230, 305, 160, 287][i / 3],
        y = i === 3 ? 136 : 191
      fill(radial(x, y, 390, '#fff', i === 3 ? '#ccc' : '#555', '#101010', '#050505'))
      circle(x, y, i === 0 ? 102 : 69, '#fff')
      if (i !== 3) circle(x + 5, y + 5, i === 0 ? 101 : 68, radial(x, y, 130, '#010101', '#111', '#333'))
      for (let j = 0; j < 7; j++) {
        c.beginPath()
        c.moveTo(0, 480)
        let h = 0
        for (let k = 0; k <= 480; k++) {
          h = h * 0.982 + rand() * 5 - 2.5
          c.lineTo(k, 245 + Math.sin(k / 79 + j * 5 + i) * 42 + Math.sin(k / 42 + i) * 13 + j * 35 + h)
        }
        c.lineTo(480, 480)
        c.fillStyle = grad(
          c.createLinearGradient(0, 230 + j * 35, 0, 340 + j * 35),
          '#070707',
          '#555',
          '#888',
        )
        c.globalAlpha = j < 2 ? 0.55 : 1
        c.fill()
      }
    } else if (i % 3 === 1) {
      if (i === 4) fill('#e0e0e0')
      c.save()
      c.translate(240, 240)
      c.rotate(-0.43 + i * 0.76)
      for (let j = 0; j < 107; j++) {
        c.beginPath()
        c.ellipse(
          82 * Math.sin(j / 31 + i),
          57 * Math.cos(j / 28),
          190 - j / 1.26,
          90 + j * 0.48,
          j * 0.034 + i,
          0,
          Math.PI * 2,
        )
        c.strokeStyle =
          i === 4 ? '#060606' : grad(c.createLinearGradient(0, -160, 80, 170), '#fff', '#222', '#ddd', '#333')
        c.lineWidth = 1.45
        c.stroke()
      }
      c.restore()
    } else if (i === 5 || i === 11) {
      fill(radial(300, 150, 410, '#606060', '#121212', '#050505'))
      c.save()
      c.translate(240, 240)
      c.rotate(i === 5 ? -0.56 : 0.31)
      for (let j = 0; j < 15; j++) {
        const x = -210 + j * 29,
          y = Math.sin(j / 3) * 68
        const face = grad(
          c.createLinearGradient(x, y - 130, x + 18, y + 97),
          '#080808',
          '#fff',
          '#666',
          '#1a1a1a',
        )
        c.fillStyle = face
        c.fillRect(x, y - 147, 21, 294)
      }
      c.restore()
    } else {
      fill(grad(c.createLinearGradient(20, 0, 120, 420), '#ddd', '#888', '#111'))
      circle(256, 209, 128, radial(160, 114, 225, '#eee', '#333', '#0a0a0a', '#111'))
      for (let j = 0; j < 78; j++) {
        const y = 275 + j * 3
        c.beginPath()
        c.moveTo(0, 500)
        for (let k = 0; k <= 480; k += 2)
          c.lineTo(k, y + Math.sin(k / 85 + i + j * 0.044) * 30 + Math.cos(k / 46 + i - j * 0.02) * 15)
        c.lineTo(480, 500)
        c.fillStyle = '#0a0a0a'
        c.fill()
        c.strokeStyle = grad(c.createLinearGradient(0, 0, 480, 0), '#222', '#888', '#111', '#888', '#444')
        c.stroke()
      }
    }
    const img = c.getImageData(0, 0, 480, 480)
    for (let n = 0; n < img.data.length; n += 4)
      img.data[n] = img.data[n + 1] = img.data[n + 2] = img.data[n] + (rand() - 0.5) * 16
    c.putImageData(img, 0, 0)
    return canvas.toDataURL()
  })
}
