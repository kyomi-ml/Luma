import { execFileSync } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { mkdirSync, writeFileSync } from 'node:fs'
import { resolve, join, dirname } from 'node:path'
import assert from 'node:assert/strict'
import { launch } from './host-test.mjs'
import { silentWave } from './fixture.mjs'

const profile = 'service-' + randomUUID()
const exe = resolve(process.env.TEST_EXE || 'release/noctlume-x64/noctlume.exe')
assert(!/Portable\.exe$/i.test(exe), 'Use the unpacked test executable')
const dir = resolve('.cache/v05/qa-' + profile, 'nosociety-music/profile/v5')
mkdirSync(dir, { recursive: true })
const file = join(dir, 'silence.wav')
writeFileSync(file, silentWave(120))
writeFileSync(join(dir, 'files.json'), JSON.stringify({ clip: file }))

function interruptService(pid) {
  // Check the direct parent, packaged executable, script and unique profile before
  // stopping exactly this process. Never enumerate or stop arbitrary Node processes.
  const script = [
    "$ErrorActionPreference='Stop'",
    '$parentId = [int]$env:TEST_PARENT',
    '$workers = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$parentId AND Name=\'node.exe\'" | Where-Object {',
    '  $_.ExecutablePath -eq $env:TEST_RUNTIME -and $_.CommandLine.Contains($env:TEST_SCRIPT) -and $_.CommandLine.Contains($env:TEST_PRIVATE)',
    '})',
    'if ($workers.Count -ne 1) {throw "Expected exactly one isolated music service"}',
    '$child = Get-Process -Id $workers[0].ProcessId',
    '$null = $child.Handle',
    'if ($child.Path -ne $env:TEST_RUNTIME -or [Math]::Abs(($child.StartTime - $workers[0].CreationDate).TotalMilliseconds) -gt 10) {throw "Process changed"}',
    '$child.Kill()',
    'if (!$child.WaitForExit(5000)) {throw "Test process did not exit"}',
  ].join('\n')
  execFileSync('pwsh', ['-NoProfile', '-NonInteractive', '-Command', script], {
    windowsHide: true,
    timeout: 20000,
    env: {
      ...process.env,
      TEST_PARENT: String(pid),
      TEST_RUNTIME: join(dirname(exe), 'node.exe'),
      TEST_SCRIPT: join(dirname(exe), 'service.cjs'),
      TEST_PRIVATE: dir,
    },
  })
}

await launch(
  async (p, ctx, root, pid) => {
    await p.evaluate(() =>
      window.music.call('storageWrite', {
        queue: [{ id: 'local-clip', file: 'clip', title: 'Тишина', artist: 'Тест', seconds: 120 }],
        position: 0,
        resume: { id: 'local-clip', time: 18 },
        settings: { resume: true, originals: false, updates: false, motion: false },
      }),
    )
    await p.reload()
    await p.locator('.mainPlay[aria-label="Играть"]').click()
    await p.locator('.mainPlay[aria-label="Пауза"]').waitFor()
    await p.waitForFunction(() => Number(document.querySelector('input[aria-label="Позиция"]').value) > 18)
    await p.evaluate(async () => {
      window.recovery = { lost: [], ready: 0 }
      window.music.events((event, data) => {
        if (event === 'service-down') window.recovery.lost.push(data)
        if (event === 'service-ready') window.recovery.ready++
      })
      await window.music.call('storageWrite', {
        lists: [
          {
            id: 'keep',
            title: 'Recovery',
            kind: 'list',
            tracks: [{ id: 'local-clip', file: 'clip', title: 'Silence', seconds: 5 }],
          },
        ],
      })
    })
    async function check() {
      // Keep service URLs in the WebView, including on assertion failures.
      const result = await p.evaluate(async () => {
        const base = await window.music.call('init')
        const url = await window.music.call('fileUrl', 'clip')
        const response = await fetch(url, { headers: { Range: 'bytes=0-3' } })
        const changed = window.recovery.lastBase !== base
        window.recovery.lastBase = base
        return {
          changed,
          current: window.musicBase === base && url.startsWith(base),
          audio: response.status === 206 && (await response.text()) === 'RIFF',
          retained: (await window.music.call('storageRead')).lists[0]?.tracks[0]?.file === 'clip',
          inactiveRetry: await window.music.call('serviceRetry'),
        }
      })
      assert.deepEqual(result, {
        changed: true,
        current: true,
        audio: true,
        retained: true,
        inactiveRetry: false,
      })
    }
    await check()
    const count = process.argv.includes('--exhaust') ? 6 : 1
    for (let i = 1; i <= count; i++) {
      interruptService(pid)
      await p.waitForFunction((n) => window.recovery?.lost.length >= n, i, { timeout: 20000 })
      const event = await p.evaluate(() => window.recovery.lost.at(-1))
      assert.deepEqual(event, { attempt: Math.min(i, 5), retrying: i <= 5 })
      if (!event.retrying) {
        assert(await p.evaluate(() => window.music.call('serviceRetry')))
      }
      await p.waitForFunction((n) => window.recovery?.ready === n, i, { timeout: 45000 })
      await check()
      const current = p.locator('input[aria-label="Позиция"]')
      await p.locator('.mainPlay[aria-label="Пауза"]').waitFor()
      await p.waitForFunction(() => Number(document.querySelector('input[aria-label="Позиция"]').value) > 18)
      const seconds = Number(await current.inputValue())
      await p.waitForFunction(
        (t) => Number(document.querySelector('input[aria-label="Позиция"]').value) > t,
        seconds,
      )
      const plays = await p.evaluate(async () => (await window.music.call('storageRead')).counts.played)
      assert.equal(plays, 1)
    }
    console.log(
      'PASS isolated service restart, resumed WAV without duplicate history, fresh URL and retained playlist',
      count,
    )
  },
  { profile, exe },
)
