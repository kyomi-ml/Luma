import { readdirSync, cpSync, writeFileSync, mkdirSync, existsSync, readFileSync } from 'node:fs'
import { join, resolve, dirname } from 'node:path'
const out = resolve('release/noctlume-x64')
mkdirSync(out, { recursive: true })
cpSync('.cache/target/release/noctlume.exe', join(out, 'noctlume.exe'))
const packages = JSON.parse(readFileSync('package-lock.json')).packages
const included = new Set()
const notices = [
  'Luma · Copyright 2026 kyomi-ml · GPL-3.0-only\nSource: https://github.com/kyomi-ml/Luma\n' +
    readFileSync('LICENSE', 'utf8'),
]
for (const [folder, pkg] of Object.entries(packages)) {
  if (!folder || pkg.dev || !existsSync(folder)) continue
  const files = readdirSync(folder).filter((file) => /^(licen[cs]e|notice)(\.(md|txt))?$/i.test(file))
  for (const file of files)
    notices.push(
      folder.slice('node_modules/'.length) +
        ' · ' +
        pkg.version +
        '\n' +
        readFileSync(join(folder, file), 'utf8'),
    )
}
for (const license of ['src/components/liquid-glass/LICENSE', 'public/LICENSE.rustify.txt',
  'crates/luma-ui/assets/LICENSE-Lucide.txt', 'crates/luma-catalog/LICENSE-SDK.txt'])
  notices.push(readFileSync(license, 'utf8'))
notices.push('AutoEq · Jaakko Pasanen, https://github.com/jaakkopasanen/AutoEq (measurement credits in profiles)')
for (const file of ['AutoEq-LICENSE.txt', 'Apache-2.txt'])
  notices.push(readFileSync(join('licenses', file), 'utf8'))
for (const manifest of ['native', 'src-tauri']) {
  const cargo = JSON.parse(
    (await import('node:child_process')).execFileSync(
      'cargo',
      [
        'metadata',
        '--locked',
        '--offline',
        '--format-version',
        '1',
        '--manifest-path',
        manifest + '/Cargo.toml',
        '--filter-platform',
        'x86_64-pc-windows-msvc',
      ],
      { maxBuffer: 67108864 },
    ),
  )
  for (const pkg of cargo.packages.filter((p) => p.source)) {
    if (included.has(pkg.id)) continue
    included.add(pkg.id)
    const dir = dirname(pkg.manifest_path)
    notices.push(pkg.name + ' ' + pkg.version + ' ' + pkg.license + '\nhttps://crates.io/crates/' + pkg.name + '/' + pkg.version)
    for (const f of readdirSync(dir).filter((n) => /^licen[cs]e/i.test(n) && !n.includes('apache')))
      if ((await import('node:fs')).statSync(join(dir, f)).isFile())
        notices.push(readFileSync(join(dir, f), 'utf8'))
  }
}
writeFileSync(join(out, 'THIRD-PARTY-NOTICES.txt'), notices.join('\n\n'))
