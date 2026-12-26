import { readFileSync, writeFileSync } from 'node:fs'

// The project ICO contains its original PNGs at nine Windows scale factors.
const icon = readFileSync('public/icon.ico')
const sizes = new Map()
for (let index = 0; index < icon.readUInt16LE(4); index++) {
  const offset = 6 + index * 16
  const size = icon[offset] || 256
  const start = icon.readUInt32LE(offset + 12)
  const length = icon.readUInt32LE(offset + 8)
  const png = icon.subarray(start, start + length)
  if (png.toString('hex', 0, 8) === '89504e470d0a1a0a') sizes.set(size, png)
}
if (!sizes.has(256) || !sizes.has(24)) throw Error('В значке требуются слои 256 и 24 пикселя')
writeFileSync('public/icon.png', sizes.get(256))
writeFileSync('public/tray.png', sizes.get(24))
