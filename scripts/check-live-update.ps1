#Requires -Version 7.0
using namespace System.Windows.Automation

# Run in test-updater.yml after the pinned Luma baseline has installed on a fresh runner.
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_ARCH -ne 'X64' -or $env:UPDATE_MODE -notin 'manual','auto') { throw 'Disposable Windows runner required.' }
foreach ($digest in @($env:NOCTLUME_MSI_HASH, $env:PAYLOAD_SHA256)) {
    if ($digest -notmatch '^[a-f0-9]{64}$') { throw 'Invalid checksum.' }
}
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'test-player-window.ps1')
$version = (Get-Content -Raw (Join-Path $PSScriptRoot '../package.json') | ConvertFrom-Json).version
$base = $env:UPDATE_BASELINE
$pins = Import-PowerShellDataFile -LiteralPath (Join-Path $PSScriptRoot 'msi-baselines.psd1')
$pin = $pins["Luma-$base-x64.msi"]
if (!$pin -or $pin[0] -cne $base) { throw 'Unknown Luma baseline.' }
if ($version -notmatch '^\d+\.\d+\.\d+$' -or [version]$version -le [version]$base) { throw 'Expected a newer release.' }
$auto = $env:UPDATE_MODE -eq 'auto'
$app = Join-Path $env:LOCALAPPDATA 'Programs\noctlume MSI\noctlume.exe'
$data = Join-Path $env:LOCALAPPDATA 'nosociety-music'
$receipt = Join-Path $data 'updates/result'
$msi = Join-Path $data "updates/Luma-$version-x64.msi"
if ((Test-Path -LiteralPath $data) -or (Get-Process noctlume -ErrorAction Ignore)) { throw 'Expected a fresh runner.' }
if ((Get-FileHash -LiteralPath $app).Hash -ne $pin[2]) {
    throw 'Unexpected baseline player.'
}
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--mute-audio --force-renderer-accessibility'
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $env:RUNNER_TEMP 'noctlume-web'
$labels = Get-Content -Raw (Join-Path $PSScriptRoot '../src/en.json') | ConvertFrom-Json -AsHashtable
$checks = 'Проверять обновления при запуске и раз в сутки'
$installOnExit = 'Загружать автоматически и устанавливать при выходе'
$player = $null

function Wait-PlayerWindow([string] $Expected) {
    $runtime = Join-Path $data "runtime/$Expected-"
    $deadline = [DateTime]::UtcNow.AddSeconds(90)
    do {
        foreach ($candidate in Get-Process noctlume -ErrorAction Ignore) {
            # The launcher, update helper and player share the same executable name.
            $path = $candidate.Path
            if ($path -and $path.StartsWith($runtime,[StringComparison]::OrdinalIgnoreCase) -and [LumaTestWindow]::Find($candidate.Id) -ne [IntPtr]::Zero) {
                if ([Diagnostics.FileVersionInfo]::GetVersionInfo($app).FileVersion -ne $Expected) { throw 'Launcher version mismatch.' }
                return $candidate
            }
        }
        Start-Sleep -Milliseconds 300
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "No installed player window for $Expected. Runtime present: $(Test-Path -LiteralPath (Join-Path $data 'runtime'))."
}

function Find-PlayerPattern([string] $Name, [AutomationPattern] $Pattern, [int] $Seconds = 45) {
    $deadline = [DateTime]::UtcNow.AddSeconds($Seconds)
    do {
        if ($player.HasExited) { throw 'Player closed before the requested action.' }
        $player.Refresh()
        try {
            $handle = [LumaTestWindow]::Find($player.Id)
            if ($handle -eq [IntPtr]::Zero) {
                Start-Sleep -Milliseconds 350
                continue
            }
            $window = [AutomationElement]::FromHandle($handle)
            foreach ($label in @($Name, $labels[$Name])) {
                if (!$label) { continue }
                $filter = [PropertyCondition]::new([AutomationElement]::NameProperty, $label)
                # A switch's text node can have the same accessible name as the checkbox.
                foreach ($element in $window.FindAll([TreeScope]::Descendants, $filter)) {
                    $action = $null
                    if ($element.Current.IsEnabled -and $element.TryGetCurrentPattern($Pattern, [ref]$action)) {
                        return $action
                    }
                }
            }
        } catch [ElementNotAvailableException] {
            # The view was replaced during the lookup.
        }
        Start-Sleep -Milliseconds 350
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "Accessible control not found or disabled: $Name"
}
function Invoke-PlayerButton([string] $Name) {
    $button = Find-PlayerPattern $Name ([InvokePattern]::Pattern)
    Write-Output "Invoking $Name"
    $button.Invoke()
    Start-Sleep -Milliseconds 400
}
function Assert-PlayerSwitch([string] $Name, [bool] $Expected) {
    $switch = Find-PlayerPattern $Name ([TogglePattern]::Pattern)
    $state = if ($Expected) { [ToggleState]::On } else { [ToggleState]::Off }
    if ($switch.Current.ToggleState -ne $state) { throw "Unexpected switch preference: $Name" }
}
function Open-UpdateSettings([bool] $Automatic, [bool] $Startup) {
    Invoke-PlayerButton 'Настройки'
    Invoke-PlayerButton 'Хранилище'
    Assert-PlayerSwitch $installOnExit $Automatic
    Assert-PlayerSwitch $checks $Startup
}
function Close-TestPlayer {
    $player.Refresh()
    if (![LumaTestWindow]::Close($player.Id) -or !$player.WaitForExit(60000)) { throw 'Test player did not exit normally.' }
}
function Test-UpdateReceipt {
    # Allow atomic replacement and removal while reading, even on a busy runner.
    try {
        $stream = [IO.File]::Open($receipt, 'Open', 'Read', [IO.FileShare]'ReadWrite, Delete')
    } catch [IO.FileNotFoundException] {
        return $false
    }
    $reader = [IO.StreamReader]::new($stream)
    try { return $reader.ReadToEnd() -ceq "$version ok" } finally { $reader.Dispose() }
}

try {
    Start-Process -FilePath $app -WindowStyle Hidden
    $player = Wait-PlayerWindow $base
    Open-UpdateSettings $false $true
    $preference = if ($auto) { $installOnExit } else { $checks }
    (Find-PlayerPattern $preference ([TogglePattern]::Pattern)).Toggle()
    Start-Sleep -Milliseconds 500
    Assert-PlayerSwitch $preference $auto
    if (!$auto) {
        Invoke-PlayerButton 'Проверить обновления'
        Invoke-PlayerButton 'Скачать обновление'
    }
    # In automatic mode the startup timer alone must find and download the release.
    $install = Find-PlayerPattern 'Установить и перезапустить' ([InvokePattern]::Pattern) 135
    if ((Get-FileHash -LiteralPath $msi).Hash -ne $env:NOCTLUME_MSI_HASH) { throw 'Downloaded MSI checksum mismatch.' }
    Write-Output "Verified the downloaded MSI for $version via $env:UPDATE_MODE"
    if ($auto) {
        Close-TestPlayer
    } else {
        $install.Invoke()
        if (!$player.WaitForExit(60000)) { throw 'Install did not close the old player.' }
    }

    # Arming first writes a provisional "installer" receipt. The helper replaces it
    # with "ok" only after checking the product registration and the new launcher.
    $deadline = [DateTime]::UtcNow.AddMinutes(4)
    while (!(Test-UpdateReceipt)) {
        if ([DateTime]::UtcNow -ge $deadline) { throw 'No successful installer receipt.' }
        Start-Sleep -Milliseconds 60
    }
    if ((Get-FileHash -LiteralPath $app).Hash -ne $env:PAYLOAD_SHA256) { throw 'Installed payload mismatch.' }
    if ($auto) {
        Start-Sleep -Seconds 3
        if (Get-Process noctlume -ErrorAction Ignore) { throw 'Unexpected restart after installation on exit.' }
        Start-Process -FilePath $app -WindowStyle Hidden
    }
    # For manual installation only the helper may launch the upgraded player.
    $player = Wait-PlayerWindow $version
    Open-UpdateSettings $auto $auto
    if (Test-Path -LiteralPath $receipt) { throw 'The updated player did not consume the receipt.' }
    Close-TestPlayer
    Write-Output "PASS UI Automation $base to $version via $env:UPDATE_MODE, MSI, payload and saved preferences"
} finally {
    if ($player -and !$player.HasExited) { Close-TestPlayer }
}
