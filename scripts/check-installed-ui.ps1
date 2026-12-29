#Requires -Version 7.0
using namespace System.Windows.Automation
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Exe,
    [Parameter(Mandatory)] [string] $Version,
    [Parameter(Mandatory)] [ValidatePattern('^installer-[a-f0-9]{32}$')] [string] $Profile,
    [Parameter(Mandatory)] [ValidateSet('first','upgrade','restart')] [string] $Phase
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'test-player-window.ps1')
$root = Join-Path (Split-Path -Parent $PSScriptRoot) ".cache/v05/qa-$Profile"
$data = Join-Path $root 'nosociety-music'
if (Get-Process noctlume -ErrorAction Ignore) { throw 'Close existing players before testing.' }
if ($Phase -eq 'first' -and (Test-Path -LiteralPath $root)) { throw 'Expected a new isolated profile.' }
if ($Phase -ne 'first' -and !(Test-Path -LiteralPath "$data/profile/v6/profile-1.sqlite3")) { throw 'Missing profile.' }
if ([Diagnostics.FileVersionInfo]::GetVersionInfo($Exe).FileVersion -ne $Version) { throw 'Launcher version mismatch.' }
[void][IO.Directory]::CreateDirectory($root)
$env:LOCALAPPDATA = $root
$env:APPDATA = $root
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--mute-audio --force-renderer-accessibility'
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $root 'web'
$runtime = (Join-Path $data "runtime/$Version-")
$player = $null
$script:playerHandle = [IntPtr]::Zero
function Get-PlayerWindow {
    $player.Refresh()
    $handle = [LumaTestWindow]::Find($player.Id)
    if ($handle -eq [IntPtr]::Zero) { return }
    try {
        $window = [AutomationElement]::FromHandle($handle)
        $bounds = $window.Current.BoundingRectangle
        if (!$bounds.IsEmpty -and $bounds.Width -ge 400 -and $bounds.Height -ge 300) {
            # Keep the verified HWND for shutdown even if the test fails while minimized.
            if ($script:playerHandle -eq [IntPtr]::Zero) { $script:playerHandle = $handle }
            return $window
        }
    } catch [ElementNotAvailableException] {
        # A transient window can disappear between enumeration and UIA lookup.
        return
    }
}
function Find-PlayerButton([string] $Name, [string] $English) {
    $deadline = [DateTime]::UtcNow.AddSeconds(35)
    do {
        $window = Get-PlayerWindow
        if (!$window) {
            Start-Sleep -Milliseconds 250
            continue
        }
        foreach ($label in @($Name, $English)) {
            $filter = [PropertyCondition]::new([AutomationElement]::NameProperty, $label)
            $element = $window.FindFirst([TreeScope]::Descendants, $filter)
            if ($element -and $element.Current.ControlType -eq [ControlType]::Button -and $element.Current.IsEnabled) { return $element }
        }
        Start-Sleep -Milliseconds 250
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "Accessible control not found: $English"
}
function Invoke-PlayerButton([string] $Name, [string] $English, [string] $ExpectedToggleState = '') {
    $button = Find-PlayerButton $Name $English
    $pattern = $null
    # WebView2 exposes aria-pressed buttons as Toggle, ordinary actions as Invoke.
    if ($ExpectedToggleState -and $button.TryGetCurrentPattern([TogglePattern]::Pattern, [ref]$pattern)) {
        $state = $pattern.Current.ToggleState.ToString()
        if ($state -cne $ExpectedToggleState) { throw "Unexpected toggle state for $English ($state)" }
        Write-Output "Toggling $English from $state"
        $pattern.Toggle()
    } elseif ($button.TryGetCurrentPattern([InvokePattern]::Pattern, [ref]$pattern)) {
        Write-Output "Invoking $English"
        $pattern.Invoke()
    } else {
        throw "No supported action pattern for $English"
    }
    # Probe immediately on minimize. The restore helper waits for the real
    # transition instead of relying on the timing of the graphics driver.
    if ($English -ne 'Minimize') { Start-Sleep -Milliseconds 400 }
}
function Test-WindowControls {
    [void](Find-PlayerButton 'Во весь экран' 'Full screen')
    $initialWindow = Get-PlayerWindow
    if (!$initialWindow) { throw 'Player window missing before full screen.' }
    $initialHandle = $initialWindow.Current.NativeWindowHandle
    $initial = $initialWindow.Current.BoundingRectangle
    Invoke-PlayerButton 'Во весь экран' 'Full screen' 'Off'
    [void](Find-PlayerButton 'Выйти из полноэкранного режима' 'Exit full screen')
    Invoke-PlayerButton 'Свернуть' 'Minimize'
    & (Join-Path $PSScriptRoot 'restore-test-window.ps1') -ProcessId $player.Id -Executable $player.Path -WindowHandle $initialHandle
    Invoke-PlayerButton 'Выйти из полноэкранного режима' 'Exit full screen' 'On'
    [void](Find-PlayerButton 'Во весь экран' 'Full screen')
    Start-Sleep -Milliseconds 1100
    $returnedWindow = Get-PlayerWindow
    if (!$returnedWindow -or $returnedWindow.Current.NativeWindowHandle -ne $initialHandle) {
        throw 'Player window missing or replaced after full screen and minimize.'
    }
    $returned = $returnedWindow.Current.BoundingRectangle
    if ($initial.IsEmpty -or $returned -ne $initial) {
        throw "Window bounds changed after full screen and minimize: $initial to $returned"
    }
    Write-Output 'PASS full screen, minimize, restore and original window bounds'
}
try {
    $launcher = Start-Process -FilePath $Exe -PassThru -WindowStyle Hidden
    $deadline = [DateTime]::UtcNow.AddSeconds(120)
    do {
        $player = Get-Process noctlume -ErrorAction Ignore | Where-Object {
            # The short-lived launcher has the same process name. Its path may
            # disappear between two property reads as the child takes over.
            $candidate = $_.Path
            $candidate -and $candidate.StartsWith($runtime,[StringComparison]::OrdinalIgnoreCase)
        } | Select-Object -First 1
        if ($player -and (Get-PlayerWindow)) { break }
        Start-Sleep -Milliseconds 300
    } while ([DateTime]::UtcNow -lt $deadline)
    if (!$player -or !(Get-PlayerWindow)) { throw 'Installed application window missing.' }
    Write-Output "Verified running window $Version"
    Start-Sleep -Seconds 2
    if ($Phase -eq 'restart') { Test-WindowControls }
    Invoke-PlayerButton 'Настроить главную' 'Customize home'
    if ($Phase -eq 'first') { Invoke-PlayerButton 'Скрыть · Моя волна' 'Hide · My Wave' }
    [void](Find-PlayerButton 'Показать · Моя волна' 'Show · My Wave')
    Invoke-PlayerButton 'Готово' 'Done'
    Invoke-PlayerButton 'Сменить профиль' 'Switch profile'
    [void](Find-PlayerButton 'Войти через Яндекс' 'Sign in with Yandex')
    if (Test-Path -LiteralPath "$data/profile/v5/session.bin") { throw 'Expected guest profile.' }
    Write-Output "PASS UI Automation $Phase $Version, start, home layout, profile switcher and login entry"
} catch {
    Write-Output "UI check failed: $($_.Exception.Message)"
    throw
} finally {
    if ($player -and !$player.HasExited) {
        $player.Refresh()
        if (![LumaTestWindow]::Close($player.Id, $script:playerHandle)) { throw 'Cannot send WM_CLOSE to the test player.' }
        if (!$player.WaitForExit(20000)) { throw 'Test player did not close normally.' }
    }
}
