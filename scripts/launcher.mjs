import { rcedit } from 'rcedit'
import { copyFileSync, readFileSync } from 'node:fs'
import { resolve } from 'node:path'
const file = resolve('.cache/launcher.exe')
copyFileSync('.cache/target/release/portable.exe', file)
const { version } = JSON.parse(readFileSync('package.json'))
await rcedit(file, {
  icon: resolve('public/icon.ico'),
  'version-string': { ProductName: 'noctlume', FileDescription: 'noctlume Portable', CompanyName: 'Kyomi' },
  'product-version': version,
  'file-version': version,
})
