import { launch } from './host-test.mjs'
import { execFile } from 'node:child_process'
import { promisify } from 'node:util'
import { resolve, join } from 'node:path'
import { writeFileSync, mkdirSync } from 'node:fs'
const profile = 'measure-' + Date.now()
const dir = resolve('.cache/v05/qa-' + profile, 'nosociety-music/profile/v5')
mkdirSync(dir, { recursive: true })
const data = Buffer.alloc(44100 * 4 * 50 + 44)
data.write('RIFF', 0)
data.writeUInt32LE(data.length - 8, 4)
data.write('WAVEfmt ', 8)
data.writeUInt32LE(16, 16)
data.writeUInt16LE(1, 20)
data.writeUInt16LE(2, 22)
data.writeUInt32LE(44100, 24)
data.writeUInt32LE(176400, 28)
data.writeUInt16LE(4, 32)
data.writeUInt16LE(16, 34)
data.write('data', 36)
data.writeUInt32LE(data.length - 44, 40)
const file = join(dir, 'silence.wav')
writeFileSync(file, data)
writeFileSync(join(dir, 'files.json'), JSON.stringify({ audio: file }))
await launch(
  async (p, ctx, root, pid) => {
    const sample = async () => {
      const command =
        '$all=Get-CimInstance Win32_Process|Select-Object ProcessId,ParentProcessId,Name;$ids=@(' +
        pid +
        ");1..4|ForEach-Object{$ids+=@($all|Where-Object {$ids.Contains([int]$_.ParentProcessId) -and !$ids.Contains([int]$_.ProcessId)}|ForEach-Object{[int]$_.ProcessId})};$ids.Count;Get-CimInstance Win32_PerfFormattedData_PerfProc_Process|Where-Object {$ids.Contains([int]$_.IDProcess)}|ForEach-Object{$_.Name+' '+[math]::Round($_.WorkingSetPrivate/1mb,1)};(Get-CimInstance Win32_PerfFormattedData_PerfProc_Process|Where-Object {$ids.Contains([int]$_.IDProcess)}|Measure-Object -Property WorkingSetPrivate -Sum).Sum/1mb;1..4|ForEach-Object{$sum=0;Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Filter \"Name like '%engtype_3D%'\"|ForEach-Object{if($_.Name -match 'pid_(\\d+)_' -and $ids.Contains([int]$matches[1])){$sum+=$_.UtilizationPercentage}};$sum;Start-Sleep -Milliseconds 1000}"
      return (
        await promisify(execFile)('powershell.exe', ['-NoProfile', '-Command', command], {
          windowsHide: true,
        })
      ).stdout
    }

    await p.evaluate(async () => {
      await window.music.call('storageWrite', {position: 0, resume: null, queue: [
        { id: 'local-audio', file: 'audio', title: 'Тест', artist: 'Тест', seconds: 50 },
      ]})
    })
    await p.reload()
    await p.waitForTimeout(10000)
    console.log('idle', await sample())
    await p.locator('.mainPlay').click()
    await p.waitForSelector('.mainPlay[aria-label="Пауза"]')
    await p.waitForTimeout(12000)
    console.log('playing', await sample())
    await p.evaluate(() => {
      window.frames05 = []
      requestAnimationFrame(function tick(t) {
        window.frames05.push(t)
        if (window.frames05.length < 600) requestAnimationFrame(tick)
      })
    })
    for (let i = 0; i < 5; i++) {
      await p.mouse.move(900, 390, { steps: 24 })
      await p.mouse.move(230, 150, { steps: 24 })
    }
    console.log(
      'timing',
      await p.evaluate(() => {
        const times = window.frames05,
          d = times
            .slice(1)
            .map((v, i) => v - times[i])
            .sort((a, b) => a - b)
        return [
          d.length,
          Math.round((1000 * d.length) / (times.at(-1) - times[0])),
          d[Math.floor(0.95 * d.length)],
          d.at(-1),
        ]
      }),
    )
  },
  { profile, exe: process.env.TEST_EXE },
)
