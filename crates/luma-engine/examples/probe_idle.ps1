# Windows process measurements for the silent Rust engine, without the UI.
# Invoked from the repository root. Honors CARGO_TARGET_DIR and TEMP.
$ErrorActionPreference = 'Stop'
$manifest = Join-Path $PSScriptRoot '..\Cargo.toml'
$messages = cargo build --manifest-path $manifest --release --example probe_idle --locked --message-format json
if ($LASTEXITCODE -ne 0) { throw 'Unable to build the measurement example' }
$binary = $messages | ForEach-Object { ConvertFrom-Json $_ } | Where-Object {
    $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'probe_idle' -and $_.executable
} | Select-Object -Last 1 -ExpandProperty executable
if (-not $binary) { throw 'Cargo did not report the example executable' }
# A sub-tick burst can round down to zero in TotalProcessorTime. Report
# scheduler cycle deltas separately. Do not convert them to wall time.
if (-not ('LumaProbe.ProcessCycles' -as [type])) {
    Add-Type -Namespace LumaProbe -Name ProcessCycles -MemberDefinition @'
    [System.Runtime.InteropServices.DllImport("kernel32.dll", SetLastError=true)]
    private static extern bool QueryProcessCycleTime(System.IntPtr process, out ulong value);
    public static ulong Read(System.IntPtr process) {
        ulong value;
        if (!QueryProcessCycleTime(process, out value)) {
            throw new System.ComponentModel.Win32Exception(System.Runtime.InteropServices.Marshal.GetLastWin32Error());
        }
        return value;
    }
'@
}
$start = [System.Diagnostics.ProcessStartInfo]::new()
$start.FileName = $binary
$start.CreateNoWindow = $true
$start.WindowStyle = [System.Diagnostics.ProcessWindowStyle]::Hidden
$start.UseShellExecute = $false
$start.RedirectStandardOutput = $true
$child = [System.Diagnostics.Process]::Start($start)
try {
    foreach ($phase in 'idle','playing','paused') {
        if ($child.StandardOutput.ReadLine() -ne "begin $phase") { throw "Missing $phase start" }
        $child.Refresh()
        $cpuStart = $child.TotalProcessorTime
        $cycles = [LumaProbe.ProcessCycles]::Read($child.Handle)
        $elapsed = [System.Diagnostics.Stopwatch]::StartNew()
        if ($child.StandardOutput.ReadLine() -ne "end $phase") { throw "Missing $phase end" }
        $elapsed.Stop()
        $child.Refresh()
        $cpu = ($child.TotalProcessorTime - $cpuStart).TotalMilliseconds
        $delta = [LumaProbe.ProcessCycles]::Read($child.Handle) - $cycles
        [pscustomobject]@{
            Phase = $phase
            ElapsedMs = $elapsed.ElapsedMilliseconds
            CpuMs = [math]::Round($cpu,2)
            CpuCycles = $delta
            OneCorePercent = [math]::Round(100 * $cpu / $elapsed.Elapsed.TotalMilliseconds,2)
            WorkingSetMiB = [math]::Round($child.WorkingSet64 / 1MB,2)
            PrivateCommitMiB = [math]::Round($child.PrivateMemorySize64 / 1MB,2)
        }
    }
    $child.WaitForExit()
    if ($child.ExitCode -ne 0) { throw 'Measurement failed' }
} finally {
    $child.Dispose()
}
