// Run from the extracted source tree as well as a git checkout.
import assert from 'node:assert/strict'
import { readFileSync, statSync, readdirSync } from 'node:fs'
import { dirname, join } from 'node:path'
const read = (file) => readFileSync(file, 'utf8')
const { version } = JSON.parse(read('package.json'))
assert.match(version, /^\d+\.\d+\.\d+$/)
assert.equal(JSON.parse(read('src-tauri/tauri.conf.json')).version, version)
const lock = JSON.parse(read('package-lock.json'))
assert.equal(lock.version, version)
assert.equal(lock.packages[''].version, version)
const crates = readdirSync('crates').filter(n => n.startsWith('luma-')).map(name => 'crates/' + name)
assert(crates.includes('crates/luma-runtime') && crates.includes('crates/luma-ui'))
for (const project of ['src-tauri', 'native', ...crates]) {
  const pkg = read(project + '/Cargo.toml').match(/name = "([^"]+)"\s+version = "([^"]+)"/)
  assert.equal(pkg[2], version)
  assert(read(project + '/Cargo.lock').replaceAll('\r', '').includes(pkg[0].replaceAll('\r', '')))
}
for (const file of ['scripts/build-msi.ps1', 'scripts/check-msi.ps1', 'installer/noctlume.wxs',
  'installer/shortcuts.wxs', 'installer/outcome.rs', 'scripts/check-msi-wizard.ps1', '.github/workflows/published-msi.yml',
  '.github/scripts/verify-hosted-player.ps1', 'scripts/msi-baselines.psd1',
  '.github/workflows/test-updater.yml', 'scripts/check-live-update.ps1',
  '.github/workflows/msi.yml', 'scripts/check-installed-ui.ps1', 'scripts/build.ps1', 'scripts/verify-release.py',
  'scripts/portable.py', 'crates/luma-ui/assets/LICENSE-Lucide.txt', 'crates/luma-catalog/LICENSE-SDK.txt',
  'scripts/check-native-player.py', 'scripts/check-native-media.ps1', 'background.html', 'scripts/check-native.ps1',
  'scripts/test-player-window.ps1', 'licenses/AutoEq-LICENSE.txt', 'licenses/Apache-2.txt', 'installer/README.md', 'public/icon.ico', 'LICENSE']) {
  assert(statSync(file).isFile(), file)
}
for (const file of ['README.md', 'README.en.md', 'cloud/site/index.html']) {
  const source = read(file)
  const download = '/releases/download/v' + version + '/Luma-' + version + '-x64.msi'
  assert(source.includes(download), file + ': missing MSI')
  assert(!/releases\/download\/[^\s)"]+\.exe/i.test(source), file + ': unexpected alternative download')
  assert(source.includes('/releases/download/v' + version + '/SHA256SUMS.txt'), file + ': checksums')
}
// Check cross-document release links against actual headings, including version numbers.
for (const file of ['docs/ARCHITECTURE.md', 'docs/DEVELOPMENT.md', 'installer/README.md']) {
  for (const [, path, hash] of read(file).matchAll(/\]\(([\w./-]+\.md)#([^)]+)\)/g)) {
    const target = read(join(dirname(file), path))
    const headings = [...target.matchAll(/^#{1,6} +(.+)$/gm)].map(([, heading]) =>
      heading.trim().toLowerCase().replace(/[^\p{L}\p{N}_ -]/gu, '').replaceAll(' ', '-'))
    assert(headings.includes(decodeURIComponent(hash)), file + ': missing heading in ' + path + '#' + hash)
  }
}
assert(read('scripts/build.ps1').includes('scripts/build-msi.ps1'))
assert(!read('.github/workflows/published-msi.yml').includes('-Portable.exe'))
assert(read('docs/BUILD.md').includes('Luma-' + version + '-x64.msi'))
assert(!lock.packages['node_modules/node-win-x64'])
assert(!Object.keys(lock.packages).some((name) => /onnxruntime|@huggingface/.test(name)))
console.log('PASS source archive, versions, packaging entry points and release links', version)
