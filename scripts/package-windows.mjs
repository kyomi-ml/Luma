import { readdirSync, cpSync, writeFileSync, mkdirSync, existsSync, readFileSync } from 'node:fs'
import { join, resolve, dirname } from 'node:path'
import { build } from 'esbuild'
const out = resolve('release/noctlume-x64')
mkdirSync(out, { recursive: true })
const payloadRoot = out
for (const name of ['noctlume', 'noctlume-output'])
  cpSync('.cache/target/release/' + name + '.exe', join(out, name + '.exe'))
cpSync('node_modules/node-win-x64/bin/node.exe', join(out, 'node.exe'))
cpSync('node_modules/@primno/dpapi/prebuilds/win32-x64/@primno+dpapi.node', join(out, 'dpapi.node'))
await build({
  entryPoints: ['desktop/service.mjs'],
  bundle: true,
  format: 'cjs',
  platform: 'node',
  external: ['./dpapi.node'],
  outfile: join(out, 'service.cjs'),
})
for (const mod of ['onnxruntime-node', 'onnxruntime-common']) {
  const source = 'node_modules/' + mod,
    target = join(payloadRoot, 'node_modules', mod)
  mkdirSync(target, { recursive: true })
  cpSync(join(source, 'package.json'), join(target, 'package.json'))
  cpSync(join(source, 'dist'), join(target, 'dist'), {
    recursive: true,
    filter: (f) => !f.endsWith('.map') && !f.endsWith('.ts'),
  })
}
const backend = 'node_modules/onnxruntime-node/bin/napi-v6/win32/x64'
cpSync(backend, join(payloadRoot, backend), { recursive: true })
await build({
  entryPoints: ['desktop/infer.cjs'],
  bundle: true,
  external: ['onnxruntime-node'],
  platform: 'node',
  outfile: join(payloadRoot, 'infer.cjs'),
})
cpSync('models', join(payloadRoot, 'models'), { recursive: true, filter: (f) => !f.endsWith('.part') })
cpSync('.cache/target/release/noctlume-output.exe', join(payloadRoot, 'noctlume-output.exe'))
const packages = JSON.parse(readFileSync('package-lock.json')).packages
const notices = [
  'noctlume · Copyright 2026 kyomi-ml · GPL-3.0-only\nSource: https://github.com/kyomi-ml/noctlume\n' +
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
for (const license of ['src/components/liquid-glass/LICENSE', 'public/LICENSE.rustify.txt'])
  notices.push(readFileSync(license, 'utf8'))
notices.push(
  'AutoEq · Jaakko Pasanen, https://github.com/jaakkopasanen/AutoEq (measurement credits in profiles)\nHTDemucs · Meta, ONNX export StemSplitio/htdemucs-onnx d54ed9e\nOPUS-MT EN-RU · Helsinki-NLP, quantized by Xenova e050376, Apache 2.0\n',
)
for (const file of readdirSync('models').filter((f) => f.endsWith('.txt')))
  notices.push(readFileSync(join('models', file), 'utf8'))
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
      { maxBuffer: 16777216 },
    ),
  )
  for (const pkg of cargo.packages.filter((p) => p.source)) {
    const dir = dirname(pkg.manifest_path)
    notices.push(pkg.name + ' ' + pkg.version + ' ' + pkg.license)
    for (const f of readdirSync(dir).filter((n) => /^licen[cs]e/i.test(n) && !n.includes('apache')))
      if ((await import('node:fs')).statSync(join(dir, f)).isFile())
        notices.push(readFileSync(join(dir, f), 'utf8'))
  }
}
writeFileSync(join(out, 'THIRD-PARTY-NOTICES.txt'), notices.join('\n\n'))
