import { execFile } from 'node:child_process'
import { promisify } from 'node:util'
import { fileURLToPath } from 'node:url'
import { resolve } from 'node:path'

const helper = fileURLToPath(new URL('./choose-folder070.py', import.meta.url))

// Start this before or immediately after the click that opens rfd. The helper
// checks both the owning executable and the isolated QA directory.
export async function chooseFolder(pid, path, playlist = false) {
  if (!Number.isSafeInteger(pid) || pid <= 0) throw Error('Expected the host-test application PID')
  await promisify(execFile)('python', [helper, String(pid), resolve(path), ...(playlist ? ['--playlist'] : [])], {
    windowsHide: true,
    timeout: 30000,
    env: { ...process.env, PYTHONUTF8: '1' },
  })
}
