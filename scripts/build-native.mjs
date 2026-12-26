import { execFileSync } from 'node:child_process'
import { resolve } from 'node:path'
// Keep machine-specific source paths out of Rust diagnostics in the shared binaries.
const flags = ['-C', 'target-feature=+crt-static']
for (const dir of [process.env.USERPROFILE, process.cwd(), process.env.CARGO_HOME].filter(Boolean)) {
  flags.push('--remap-path-prefix=' + resolve(dir) + '=/source')
}
for (const manifest of ['native', 'src-tauri'])
  execFileSync(
    'cargo',
    [
      'build',
      '--manifest-path',
      manifest + '/Cargo.toml',
      '--target-dir',
      '.cache/target',
      '--release',
      '--locked',
    ],
    {
      stdio: 'inherit',
      env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: flags.join('\x1f') },
    },
  )
