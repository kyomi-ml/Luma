// The in-process service introduced in 4.0 restarts with the player. Keep
// exercising the compatibility WebView's IPC and random loopback endpoint.
import { execFileSync } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { mkdirSync, writeFileSync } from 'node:fs'
import { resolve, join } from 'node:path'
import assert from 'node:assert/strict'
import { launch } from './host-test.mjs'
import { silentWave } from './fixture.mjs'

const profile = 'service-' + randomUUID()
const exe = resolve(process.env.TEST_EXE || 'release/noctlume-x64/noctlume.exe')
assert(!/Portable\.exe$/i.test(exe), 'Use the unpacked test executable')
const dir = resolve('.cache/v05/qa-' + profile, 'nosociety-music/profile/v5')
mkdirSync(dir, { recursive: true })
const file = join(dir, 'silence.wav')
writeFileSync(file, silentWave(28))
writeFileSync(join(dir, 'files.json'), JSON.stringify({ clip: file }))
const count = process.argv.includes('--exhaust') ? 7 : 2
const endpoints = new Set()

function assertInProcess(pid) {
  const script = [
    "$ErrorActionPreference='Stop'",
    '$idToCheck = [int]$env:TEST_PARENT',
    'if ((Get-Process -Id $idToCheck).Path -ne $env:TEST_APP) {throw "Unexpected host"}',
    'if (Get-CimInstance Win32_Process -Filter "ParentProcessId=$idToCheck AND Name=\'node.exe\'") {throw "Unexpected Node worker"}',
  ].join('\n')
  execFileSync('pwsh', ['-NoProfile', '-NonInteractive', '-Command', script], {
    windowsHide: true,
    timeout: 20000,
    env: { ...process.env, TEST_PARENT: String(pid), TEST_APP: exe },
  })
}

for (let cycle = 0; cycle < count; cycle++) {
  await launch(async (page, _ctx, _root, pid) => {
    await page.locator('.homeView').waitFor()
    if (!cycle) {
      await page.evaluate(async () => {
        const track = { id: 'local-clip', file: 'clip', title: 'Тишина', artist: 'Тест', seconds: 28 }
        await window.music.call('storageWrite', {
          queue: [track], position: 0, resume: { id: 'local-clip', time: 18 },
          settings: { resume: true, originals: false, updates: false, motion: false },
          lists: [{ id: 'keep', title: 'Recovery', kind: 'list', tracks: [track] }],
        })
      })
      await page.reload()
      await page.locator('.homeView').waitFor()
    }
    const result = await page.evaluate(async () => {
      const base = await window.music.call('init')
      const url = await window.music.call('fileUrl', 'clip')
      const data = await window.music.call('storageRead')
      const res = await fetch(url, { headers: { Range: 'bytes=0-3' } })
      const miss = await fetch(await window.music.call('fileUrl', 'missing'))
      const tail = await fetch(url, { headers: { Range: 'bytes=44-47' } })
      return {
        current: window.musicBase === base && url.startsWith(base),
        audio: res.status === 206 && (await res.text()) === 'RIFF',
        recovered: miss.status === 404 && tail.status === 206 && (await tail.arrayBuffer()).byteLength === 4,
        retained: data.lists[0]?.tracks[0]?.file === 'clip' && data.queue[0]?.id === 'local-clip',
        inactiveRetry: await window.music.call('serviceRetry'),
        // Only a digest of a random endpoint leaves the WebView, never a playable URL.
        fingerprint: Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(base)))).join('.'),
      }
    })
    const { fingerprint, ...checks } = result
    assert.deepEqual(checks, { current: true, audio: true, recovered: true, retained: true, inactiveRetry: false })
    assert(!endpoints.has(fingerprint), 'Loopback endpoint reused after shutdown')
    endpoints.add(fingerprint)
    assertInProcess(pid)
  }, { profile, exe })
}
console.log('PASS in-process service, fresh URLs, missing-file recovery, retained queue and playlist across launches', count)
