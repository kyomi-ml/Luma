#Requires -Version 5.1
<#
.SYNOPSIS
  Check the native Luma Windows media session twice, with a synthetic library.
.DESCRIPTION
  No arguments run deterministic fixture checks only. They neither load WinRT
  nor launch a process. For live readback use a clean, disposable GitHub-hosted
  Windows x64 VM and Windows PowerShell 5.1 (shell: powershell in Actions).
  Build the executable with --features qa. Never use a release executable.
  Only the QA child sees LUMA_QA_SMTC=1. It selects the virtual audio output
  and writes one result.jsonl marker per stage in a fresh test directory.
  The script observes the Windows session, then acknowledges the stage. It
  sends play and pause requests only to the verified synthetic session on
  that VM. It never uses global keys, opens a widget or changes volume.
  A VM missing a transport reports SKIP. Pass -RequireTransport on Windows
  images offering SMTC to turn a missing transport into a hard failure.
.EXAMPLE
  .\scripts\check-native-media.ps1
.EXAMPLE
  .\scripts\check-native-media.ps1 -Exe .\src-tauri\target\debug\noctlume.exe -RequireTransport
#>
[CmdletBinding(DefaultParameterSetName='Fixture')]
param(
    [Parameter(ParameterSetName='Fixture')] [switch] $Fixture,
    [Parameter(Mandatory, ParameterSetName='Live')] [ValidateNotNullOrEmpty()] [string] $Exe,
    [Parameter(ParameterSetName='Live')] [switch] $RequireTransport
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Set-StrictMode -Version Latest

# Keep the script ASCII so PS 5.1 can read the same test titles in every locale.
$script:Track = ConvertFrom-Json '"\u041f\u0435\u0440\u043b\u0430\u043c\u0443\u0442\u0440"'
$script:Artist = ConvertFrom-Json '"\u041b\u0443\u043d\u0430"'
$script:Album = ConvertFrom-Json '"\u0421\u0435\u0440\u0435\u0431\u0440\u043e"'
$script:Steps = @('media-playing', 'media-one', 'media-two', 'media-paused', 'media-next', 'media-private')

function Get-LumaExpectedMedia([string] $Stage) {
    if ($script:Steps -cnotcontains $Stage) { throw 'Unknown SMTC fixture stage.' }
    $masked = $Stage -ceq 'media-private'
    $title = $script:Track + ' 1'
    if ($Stage -ceq 'media-next') { $title = $script:Track + ' 2' }
    $artist = $script:Artist
    if ($Stage -ceq 'media-one') { $artist = 'Line 1' }
    if ($Stage -ceq 'media-two') { $artist = 'Line 2' }
    $album = $script:Album
    if ($masked) { $title = 'Luma'; $artist = ''; $album = '' }
    $status = if ($Stage -ceq 'media-paused') { 'Paused' } else { 'Playing' }
    [pscustomobject]@{ Title=$title; Artist=$artist; Album=$album; Status=$status; Private=$masked }
}

function Assert-LumaSessionOwner([int] $Count, [string] $Application) {
    if ($Count -gt 1) { throw 'More than one global media session was observed.' }
    if ($Count -eq 1 -and ($Application -notmatch 'noctlume|luma' -or
        $Application -match 'webview|msedge|chrome|firefox')) {
        throw 'Unexpected media owner on the disposable runner. No metadata was read.'
    }
}

function Get-LumaMediaMismatch($Expected, $View, [string] $Baseline) {
    # Only emit fixed field names, recognized transport states and numeric
    # timeline values. Never log text, identifiers, paths or artwork hashes.
    $issues = [Collections.Generic.List[string]]::new()
    if (!$View.Current) { $issues.Add('not-current') }
    if ($View.Status -cne $Expected.Status) {
        $actual = if ($View.Status -cin @('Closed','Opened','Changing','Stopped','Playing','Paused')) {
            $View.Status
        } else { 'unknown' }
        $issues.Add("status=$actual")
    }
    foreach ($field in @('Title','Artist','Album')) {
        if ($View.$field -cne $Expected.$field) {
            $kind = if ([string]::IsNullOrEmpty($View.$field)) { 'empty' } else { 'different' }
            $issues.Add("$field=$kind")
        }
    }
    # Luma registers both commands on SystemMediaTransportControls. The
    # global reader exposes the command available in the CURRENT state.
    # Validate pause during playback and play after we actually pause.
    $action = if ($Expected.Status -ceq 'Playing') { 'PauseEnabled' } else { 'PlayEnabled' }
    foreach ($field in @($action,'PreviousEnabled','NextEnabled')) {
        if (!$View.$field) { $issues.Add("$field=false") }
    }
    if ($null -eq $View.Duration -or [double]::IsNaN($View.Duration) -or
        $View.Duration -lt 59.5 -or $View.Duration -gt 60.5) {
        $issues.Add('duration=' + [Math]::Round([double]$View.Duration,3))
    }
    if ($Expected.Status -ceq 'Paused' -and ($null -eq $View.Position -or
        [double]::IsNaN($View.Position) -or [Math]::Abs($View.Position - 20.0) -gt 1.0)) {
        $issues.Add('position=' + [Math]::Round([double]$View.Position,3))
    }
    if ($Expected.Private) {
        if (![string]::IsNullOrEmpty($View.Cover)) { $issues.Add('cover=private-leak') }
    } elseif ([string]::IsNullOrEmpty($View.Cover)) {
        $issues.Add('cover=missing')
    } elseif ($View.Cover -cnotmatch '^[A-Za-z0-9+/]{43}=$') {
        $issues.Add('cover=invalid')
    } elseif ($Baseline -and $View.Cover -cne $Baseline) {
        $issues.Add('cover=changed')
    }
    return ($issues -join ',')
}

function Test-LumaMediaSnapshot($Expected, $View, [string] $Baseline) {
    return [string]::IsNullOrEmpty((Get-LumaMediaMismatch $Expected $View $Baseline))
}

function Read-LumaStageLog([string] $File) {
    # Rust owns one writer for the duration of the entire run. ReadAllText
    # opens with FileShare.Read and conflicts with that handle on Windows.
    $stream = [IO.File]::Open($File, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::ReadWrite)
    try {
        $reader = [IO.StreamReader]::new($stream, [Text.Encoding]::UTF8)
        try { return $reader.ReadToEnd() }
        finally { $reader.Dispose() }
    } finally { $stream.Dispose() }
}

function Get-LumaMediaTrace([string] $Text) {
    # This file is separate from stage markers because the artwork can be
    # ready after the first marker. Allow only known flags and numeric codes.
    $values = [ordered]@{}
    foreach ($line in ($Text -split "\x0a")) {
        if ($line -cmatch '^recording=00000001$') {
            $values.Clear()
        } elseif ($line -cmatch '^(private|title|artist|album|line|next|previous|seek|duration60|seekHook|coverPng|coverStream)=0000000([01])$') {
            $values[$Matches[1]] = $Matches[2]
        } elseif ($line -cmatch '^(transportHr|timelineHr|coverHr)=([0-9A-F]{8})$') {
            $values[$Matches[1]] = '0x' + $Matches[2]
        }
    }
    if (!$values.Count) { return 'unavailable' }
    return (($values.GetEnumerator() | ForEach-Object { $_.Key + '=' + $_.Value }) -join ',')
}

function Read-LumaMediaTrace {
    try {
        $file = Join-Path $script:Root 'smtc-qa.txt'
        if ([IO.File]::Exists($file) -and (Get-Item -LiteralPath $file).Length -lt 65536) {
            return Get-LumaMediaTrace (Read-LumaStageLog $file)
        }
    } catch { return 'unavailable' }
    return 'unavailable'
}

function ConvertFrom-LumaStage([string] $Text, [int] $Index) {
    # Never parse the last, potentially incomplete write.
    $lines = @($Text -split "\x0a")
    if ($lines.Count -lt ($Index + 2)) { return $null }
    try { $item = ConvertFrom-Json -InputObject $lines[$Index] }
    catch { throw 'Invalid SMTC stage JSON.' }
    $name = $script:Steps[$Index]
    if ($item.stage -cne $name -or $item.error -or $item.storage) { throw "Unexpected or failed QA stage, expected $name." }
    if ($item.playing -isnot [bool] -or $item.playing -ne ($name -cne 'media-paused')) {
        throw "The silent engine is in the wrong state at $name."
    }
    if ($item.index -ne [int]($Index -ge 4) -or $item.queue -ne 12 -or
        $item.duration -lt 59.5 -or $item.duration -gt 60.5) {
        throw "The synthetic queue or duration was wrong at $name."
    }
    if ($name -ceq 'media-paused' -and [Math]::Abs($item.elapsed - 20.0) -gt 1.0) {
        throw 'The silent player missed its seek.'
    }
    if ($item.smtc -isnot [bool] -or $item.activeTransport -isnot [bool]) {
        throw 'The QA host did not report native transport capability flags.'
    }
    if ($item.activeTransport -ne $item.smtc) { throw 'An available transport did not become active.' }
    return $item
}

function Invoke-LumaMediaFixtures {
    $trace = @(
        'recording=00000001', 'coverPng=00000001', 'coverHr=00000000',
        'recording=00000001', 'private=00000000', 'next=00000001',
        'title=synthetic-only', 'unexpected=00000001', 'timelineHr=80070057',
        'coverStream=00000000', 'coverHr=DEADBEEF injected', 'coverHr=000'
    ) -join [char]10
    if ((Get-LumaMediaTrace $trace) -cne 'private=0,next=1,timelineHr=0x80070057,coverStream=0') {
        throw 'SMTC trace accepted stale, incomplete or untrusted fields.'
    }
    $baseline = [Convert]::ToBase64String((New-Object 'System.Byte[]' 32))
    $record = ''
    for ($i = 0; $i -lt $script:Steps.Count; $i++) {
        $name = $script:Steps[$i]
        $expected = Get-LumaExpectedMedia $name
        $view = [pscustomobject]@{
            Current=$true; Title=$expected.Title; Artist=$expected.Artist; Album=$expected.Album
            PlayEnabled=$true; PauseEnabled=$true; PreviousEnabled=$true; NextEnabled=$true
            Status=$expected.Status; Duration=60.0; Position=20.0; Cover=$baseline
        }
        if ($expected.Private) { $view.Cover = '' }
        if (!(Test-LumaMediaSnapshot $expected $view $baseline)) { throw "Fixture did not validate at $name." }
        # Cover both the publisher's paired flags and the state-dependent
        # projection observed in the Windows global session manager.
        $action = if ($expected.Status -ceq 'Playing') { 'PauseEnabled' } else { 'PlayEnabled' }
        $view.PlayEnabled = $expected.Status -ceq 'Paused'
        $view.PauseEnabled = $expected.Status -ceq 'Playing'
        if (!(Test-LumaMediaSnapshot $expected $view $baseline)) { throw "Wrong command required for $name." }
        $reversed = $view.PSObject.Copy()
        $reversed.PlayEnabled = !$view.PlayEnabled
        $reversed.PauseEnabled = !$view.PauseEnabled
        if ((Get-LumaMediaMismatch $expected $reversed $baseline) -cne "$action=false") {
            throw "Accepted an unusable play/pause button at $name."
        }
        $badView = $view.PSObject.Copy()
        $badView.Title = 'synthetic-only'
        $badView.Artist = 'synthetic-only'
        $badView.Album = 'synthetic-only'
        $badView.Status = 'synthetic-only'
        $badView.Duration = 0
        $badView.Cover = 'synthetic-only'
        foreach ($control in @('PlayEnabled','PauseEnabled','PreviousEnabled','NextEnabled')) {
            $badView.$control = $false
        }
        $issues = Get-LumaMediaMismatch $expected $badView $baseline
        $coverIssue = if ($expected.Private) { 'private-leak' } else { 'invalid' }
        if ($issues -cne "status=unknown,Title=different,Artist=different,Album=different,$action=false,PreviousEnabled=false,NextEnabled=false,duration=0,cover=$coverIssue") {
            throw 'The SMTC mismatch diagnostic leaked data or omitted a failing field.'
        }
        $view.Cover = [Convert]::ToBase64String([byte[]](1..32))
        if (Test-LumaMediaSnapshot $expected $view $baseline) { throw 'Accepted stale artwork.' }
        $view.Cover = if ($expected.Private) { '' } else { $baseline }
        $view.Artist = 'stale'
        if (Test-LumaMediaSnapshot $expected $view $baseline) { throw 'Accepted stale metadata.' }
        $view.Artist = $expected.Artist
        $view.Current = $false
        if (Test-LumaMediaSnapshot $expected $view $baseline) { throw 'Accepted a non-current media session.' }
        $view.Current = $true
        if ($expected.Status -ceq 'Paused') {
            $view.Position = 0
            if (Test-LumaMediaSnapshot $expected $view $baseline) { throw 'Accepted a missed seek.' }
        }
        $item = @{
            stage=$name; smtc=$true; activeTransport=$true; error=$null; storage=$null
            playing=($expected.Status -ceq 'Playing'); queue=12; index=[int]($i -ge 4)
            duration=60; elapsed=20
        }
        $record += (ConvertTo-Json -InputObject $item -Compress)
        if ($null -ne (ConvertFrom-LumaStage $record $i)) { throw 'Accepted a partial stage.' }
        $record += [char]10
        $step = ConvertFrom-LumaStage $record $i
        if ($step.stage -cne $name) { throw 'Did not read the completed stage.' }
    }
    # Reproduce the exact sharing mode of a live writer, including an
    # incomplete last line that must not be accepted as a completed stage.
    $file = [IO.Path]::GetTempFileName()
    try {
        $writer = [IO.File]::Open($file, [IO.FileMode]::Open, [IO.FileAccess]::Write, [IO.FileShare]::ReadWrite)
        try {
            $data = [Text.Encoding]::UTF8.GetBytes($record)
            $writer.Write($data, 0, $data.Length - 1)
            $writer.Flush()
            $index = $script:Steps.Count - 1
            if ($null -ne (ConvertFrom-LumaStage (Read-LumaStageLog $file) $index)) {
                throw 'Partial write accepted while the log was open.'
            }
            $writer.WriteByte(10)
            $writer.Flush()
            if ((ConvertFrom-LumaStage (Read-LumaStageLog $file) $index).stage -cne $script:Steps[$index]) {
                throw 'Did not read the last stage while the log was open.'
            }
        } finally { $writer.Dispose() }
    } finally { Remove-Item -LiteralPath $file -Force }
    Assert-LumaSessionOwner 0 ''
    Assert-LumaSessionOwner 1 'Luma'
    foreach ($case in @(@(2, 'Luma'), @(1, 'Luma WebView2'), @(1, 'other'))) {
        $caught = $false
        try { Assert-LumaSessionOwner $case[0] $case[1] } catch { $caught = $true }
        if (!$caught) { throw 'A duplicate or unrelated session was accepted.' }
    }
    foreach ($field in @('activeTransport', 'queue', 'duration', 'stage', 'error', 'playing')) {
        $bad = ConvertFrom-Json -InputObject ($record -split "\x0a")[0]
        $bad.$field = if ($field -eq 'error') { 'unexpected' } else { $false }
        $caught = $false
        try { $null = ConvertFrom-LumaStage ((ConvertTo-Json $bad -Compress) + [char]10) 0 }
        catch { $caught = $true }
        if (!$caught) { throw "Accepted an invalid $field in the host marker." }
    }
    Write-Output 'PASS Native media fixtures, six stages, duplicate rejection, metadata, cover, seek and privacy. No WinRT or player launched.'
}

if ($PSCmdlet.ParameterSetName -eq 'Fixture') {
    Invoke-LumaMediaFixtures
    return
}

# This guard must stay before Add-Type, any projection of a WinRT interface,
# file mutation and process start, including when a path was supplied manually.
if ($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or
    $env:RUNNER_ARCH -cne 'X64' -or $env:RUNNER_OS -cne 'Windows' -or
    $PSVersionTable.PSEdition -cne 'Desktop' -or ![Environment]::Is64BitProcess -or
    [string]::IsNullOrWhiteSpace($env:RUNNER_TEMP)) {
    throw 'Live SMTC readback is reserved for a disposable GitHub-hosted Windows x64 runner in Windows PowerShell 5.1.'
}
function Read-LumaAsyncResult($Operation, [type] $ResultType) {
    $pending = $script:AsTask.MakeGenericMethod($ResultType).Invoke($null, @($Operation))
    if (!$pending.Wait(2500)) { throw 'WinRT operation timed out.' }
    $pending.GetAwaiter().GetResult()
}

function Initialize-LumaReader {
    Add-Type -AssemblyName System.Runtime.WindowsRuntime
    $script:AsTask = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
        $_.Name -ceq 'AsTask' -and $_.GetParameters().Length -eq 1 -and
        $_.GetParameters()[0].ParameterType.Name -ceq ('IAsyncOperation' + [char]96 + '1')
    } | Select-Object -First 1
    $script:AsStream = [System.IO.WindowsRuntimeStreamExtensions].GetMethods() | Where-Object {
        $_.Name -ceq 'AsStreamForRead' -and $_.GetParameters().Length -eq 1
    } | Select-Object -First 1
    if (!$script:AsTask -or !$script:AsStream) { throw 'Missing Windows Runtime projection methods.' }
    $managerType = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager, Windows.Media.Control, ContentType=WindowsRuntime]
    $script:MediaType = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties, Windows.Media.Control, ContentType=WindowsRuntime]
    $script:StreamType = [Windows.Storage.Streams.IRandomAccessStreamWithContentType, Windows.Storage.Streams, ContentType=WindowsRuntime]
    $script:Manager = Read-LumaAsyncResult ($managerType::RequestAsync()) $managerType
}

function Get-LumaSession {
    $sessions = @($script:Manager.GetSessions())
    $owner = if ($sessions.Count -eq 1) { $sessions[0].SourceAppUserModelId } else { '' }
    Assert-LumaSessionOwner $sessions.Count $owner
    if ($sessions.Count -eq 1) { return $sessions[0] }
}

function Get-LumaCoverHash($Thumbnail) {
    $image = Read-LumaAsyncResult ($Thumbnail.OpenReadAsync()) $script:StreamType
    # PowerShell projects this as __ComObject. Bind the read-only overload.
    $stream = $script:AsStream.Invoke($null, @($image))
    try {
        if ($stream.Length -lt 24 -or $stream.Length -gt 1048576) { throw 'Invalid SMTC artwork size.' }
        $digest = [Security.Cryptography.SHA256]::Create()
        try { return [Convert]::ToBase64String($digest.ComputeHash($stream)) }
        finally { $digest.Dispose() }
    } finally { $stream.Dispose() }
}

function Get-LumaSnapshot($Session, [bool] $Private) {
    $script:ReaderWaitingFor = 'current Windows media session'
    $current = $script:Manager.GetCurrentSession()
    if (!$current -or $current.SourceAppUserModelId -cne $Session.SourceAppUserModelId) { return }
    $script:ReaderWaitingFor = 'playback information'
    $info = $Session.GetPlaybackInfo()
    if (!$info) { return }
    $script:ReaderWaitingFor = 'transport controls'
    if (!$info.Controls) { return }
    $script:ReaderWaitingFor = 'timeline properties'
    $time = $Session.GetTimelineProperties()
    if (!$time) { return }
    $script:ReaderWaitingFor = 'media properties'
    $media = Read-LumaAsyncResult ($Session.TryGetMediaPropertiesAsync()) $script:MediaType
    if (!$media) { return }
    $cover = ''
    if ($media.Thumbnail) {
        # The private card must have no thumbnail, not even a placeholder.
        if ($Private) { $cover = 'unexpected' }
        else { $cover = Get-LumaCoverHash $media.Thumbnail }
    }
    [pscustomobject]@{
        Current=$true; Title=$media.Title; Artist=$media.Artist; Album=$media.AlbumTitle
        Status=$info.PlaybackStatus.ToString(); Duration=$time.EndTime.TotalSeconds
        Position=$time.Position.TotalSeconds; Cover=$cover
        PlayEnabled=$info.Controls.IsPlayEnabled; PauseEnabled=$info.Controls.IsPauseEnabled
        PreviousEnabled=$info.Controls.IsPreviousEnabled; NextEnabled=$info.Controls.IsNextEnabled
    }
}
function Test-LumaTransportCommands($Session, [int] $Round) {
    # Called after three matching snapshots of the first tagged test track.
    # Only address this session object, never whatever happens to be current.
    $expected = Get-LumaExpectedMedia 'media-playing'
    foreach ($status in @('Paused','Playing')) {
        $info = $Session.GetPlaybackInfo()
        if ($Round -eq 2) {
            if (!$info.Controls.IsPlayPauseToggleEnabled) { throw 'Play/pause toggle unavailable.' }
            $operation = $Session.TryTogglePlayPauseAsync()
        } elseif ($status -ceq 'Paused') {
            if (!$info.Controls.IsPauseEnabled) { throw 'Pause unavailable during playback.' }
            $operation = $Session.TryPauseAsync()
        } else {
            if (!$info.Controls.IsPlayEnabled) { throw 'Play unavailable while paused.' }
            $operation = $Session.TryPlayAsync()
        }
        if (!(Read-LumaAsyncResult $operation ([bool]))) { throw "Windows rejected the request for $status." }
        $clock = [Diagnostics.Stopwatch]::StartNew()
        do {
            $observed = Get-LumaSession
            if (!$observed -or $observed.SourceAppUserModelId -cne $Session.SourceAppUserModelId) {
                throw 'The verified media session disappeared during a transport request.'
            }
            $view = Get-LumaSnapshot $Session $false
            if ($view -and $view.Status -ceq $status) {
                if ($view.Title -cne $expected.Title -or $view.Artist -cne $expected.Artist -or
                    $view.Album -cne $expected.Album -or $view.Cover -cne $script:CoverHash) {
                    throw 'The selected track or artwork changed during pause/resume.'
                }
                if (($status -ceq 'Paused' -and $view.PlayEnabled) -or
                    ($status -ceq 'Playing' -and $view.PauseEnabled)) { break }
            }
            if ($clock.Elapsed.TotalSeconds -gt 3.5) { throw "No $status response to the Windows command." }
            Start-Sleep -Milliseconds 100
        } while ($true)
    }
    Write-Output "PASS SMTC pause and resume, current track and artwork retained, run $Round."
}
function Wait-LumaStage([Diagnostics.Process] $Player, [int] $Index, [int] $Round) {
    $mark = $null
    $stable = 0
    $name = $script:Steps[$Index]
    $expected = Get-LumaExpectedMedia $name
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $reason = 'host marker'
    $lastMismatch = 'none'
    $reads = 0
    do {
        if ($Player.HasExited) { throw "The QA process exited before $name." }
        $session = Get-LumaSession
        if (!$mark -and [IO.File]::Exists($script:Record)) {
            $mark = ConvertFrom-LumaStage (Read-LumaStageLog $script:Record) $Index
            if ($mark) {
                if ($Index -eq 0 -and $null -eq $script:TransportAvailable) {
                    $script:TransportAvailable = $mark.smtc
                    if (!$mark.smtc -and $RequireTransport) { throw 'The QA host reported no Windows transport.' }
                }
                if ($script:TransportAvailable -ne $mark.smtc) {
                    throw "Native transport availability changed at $name."
                }
                $clock.Restart()
            }
        }
        if ($mark) {
            $valid = $false
            $reason = 'Windows media session'
            if (!$script:TransportAvailable) {
                if ($session) { throw 'Unexpected media session while the native transport is unavailable.' }
                $valid = $true
            } elseif ($session) {
                $view = Get-LumaSnapshot $session $expected.Private
                $reason = $script:ReaderWaitingFor
                if ($view) {
                    $reads++
                    $mismatch = Get-LumaMediaMismatch $expected $view $script:CoverHash
                    $valid = [string]::IsNullOrEmpty($mismatch)
                    if (!$valid) { $lastMismatch = $mismatch }
                    $reason = 'three consecutive matching snapshots'
                    if ($valid -and !$script:CoverHash) { $script:CoverHash = $view.Cover }
                }
            }
            if ($valid) { $stable++ } else { $stable = 0 }
            if ($stable -ge 3) {
                if ($Index -eq 0 -and $script:TransportAvailable) {
                    Test-LumaTransportCommands $session $Round
                }
                [IO.File]::WriteAllText((Join-Path $script:Root ($name + '.ack')), 'ok')
                return
            }
        }
        Start-Sleep -Milliseconds 120
    } while ($clock.Elapsed.TotalSeconds -lt 8)
    $trace = Read-LumaMediaTrace
    throw "Timeout at $name waiting for $reason. Reads=$reads stable=$stable mismatches=$lastMismatch. Native=$trace."
}

function Invoke-LumaRun([int] $Round) {
    if (Get-LumaSession) { throw 'An existing session was present before startup.' }
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $script:Binary.FullName
    $start.WorkingDirectory = $script:Binary.DirectoryName
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
    $start.EnvironmentVariables['LUMA_QA_ROOT'] = $script:Root
    $start.EnvironmentVariables['LUMA_QA_SMTC'] = '1'
    $start.EnvironmentVariables['LOCALAPPDATA'] = Join-Path $script:Root 'local'
    $start.EnvironmentVariables['APPDATA'] = Join-Path $script:Root 'roaming'
    $start.EnvironmentVariables['TEMP'] = Join-Path $script:Root 'tmp'
    $start.EnvironmentVariables['TMP'] = Join-Path $script:Root 'tmp'
    $player = [Diagnostics.Process]::Start($start)
    try {
        for ($i = 0; $i -lt $script:Steps.Count; $i++) {
            Wait-LumaStage $player $i $Round
        }
        $clock = [Diagnostics.Stopwatch]::StartNew()
        do {
            $session = Get-LumaSession
            if ($player.HasExited -and !$session) { break }
            Start-Sleep -Milliseconds 100
        } while ($clock.Elapsed.TotalSeconds -lt 8)
        if (!$player.HasExited) { throw 'The QA process did not shut down.' }
        if ($session) { throw 'A media session survived application shutdown.' }
        if ($player.ExitCode -ne 0 -or [IO.File]::Exists((Join-Path $script:Root 'panic.log')) -or
            [IO.File]::Exists((Join-Path $script:Root 'timeout'))) {
            throw 'The QA process failed.'
        }
    } finally {
        try {
            # Never locate or stop another application by name.
            if (!$player.HasExited) {
                $player.Kill()
                if (!$player.WaitForExit(4000)) { throw 'Failed to stop the child QA process.' }
            }
        } finally { $player.Dispose() }
    }
    Write-Output "Validated six host markers and clean shutdown in run $Round."
}
function Assert-LumaRoot {
    $directory = Get-Item -LiteralPath $script:Root -Force
    if ($directory.FullName -cne $script:Root -or $directory.Parent.FullName -cne $script:Base -or
        ($directory.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        [IO.File]::ReadAllText($script:Marker) -cne $script:Tag) {
        throw 'Unexpected QA directory. Refusing cleanup.'
    }
    # Windows PowerShell 5 can follow junctions on recursive removal.
    $todo = [Collections.Generic.Stack[IO.DirectoryInfo]]::new()
    $todo.Push($directory)
    while ($todo.Count) {
        foreach ($entry in $todo.Pop().EnumerateFileSystemInfos()) {
            if ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint) {
                throw 'Unexpected reparse point in QA directory. Refusing cleanup.'
            }
            if ($entry -is [IO.DirectoryInfo]) { $todo.Push($entry) }
        }
    }
}

$script:Binary = Get-Item -LiteralPath $Exe
if ($script:Binary.PSIsContainer -or $script:Binary.Name -notin @('noctlume.exe', 'luma.exe')) {
    throw 'Expected a Luma QA executable.'
}
try { Initialize-LumaReader }
catch {
    # Some Windows Server images omit the media component entirely. Do not
    # convert failed sessions, assertion failures or general exceptions to SKIP.
    $code = $_.Exception.GetBaseException().HResult.ToString('X8')
    $absent = $_.FullyQualifiedErrorId -like 'TypeNotFound*' -or
        $code -in @('80040154', '80040111', '80070424', '80070426', '80004002')
    if (!$absent -or $RequireTransport) { throw }
    Write-Output "::warning::SKIP Windows media reader is unavailable on this VM ($code)."
    return
}
if (Get-LumaSession) { throw 'Expected a clean Windows desktop with no media session.' }
$script:CoverHash = ''
$script:TransportAvailable = $null
$script:Base = (Get-Item -LiteralPath $env:RUNNER_TEMP).FullName
$script:Tag = [Guid]::NewGuid().ToString('N')
$script:Root = Join-Path $script:Base ('luma-smtc-' + $script:Tag)
$script:Record = Join-Path $script:Root 'result.jsonl'
$script:Marker = Join-Path $script:Root '.luma-test-only'
$null = New-Item -ItemType Directory -Path $script:Root
[IO.File]::WriteAllText($script:Marker, $script:Tag)
try {
    foreach ($directory in @('local', 'roaming', 'tmp')) {
        $null = [IO.Directory]::CreateDirectory((Join-Path $script:Root $directory))
    }
    Invoke-LumaRun 1
    # Keep the actual SQLite profile, remove only handshake artifacts.
    Assert-LumaRoot
    Remove-Item -LiteralPath $script:Record
    foreach ($stage in $script:Steps) {
        Remove-Item -LiteralPath (Join-Path $script:Root ($stage + '.ack'))
    }
    Invoke-LumaRun 2
} finally {
    Assert-LumaRoot
    Remove-Item -LiteralPath $script:Root -Recurse -Force
}
if (!$script:TransportAvailable) {
    Write-Output '::warning::SKIP Windows SMTC is unavailable. The silent player completed both runs without exporting a session.'
} else {
    Write-Output 'PASS Windows SMTC. Exactly one current native session, two launches, covers, lyrics, pause, seek, next, privacy, clean shutdown.'
}
