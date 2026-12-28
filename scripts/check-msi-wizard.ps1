#Requires -Version 7.0
using namespace System.Windows.Automation
[CmdletBinding()]
param([Parameter(Mandatory)] [string] $Path, [switch] $InstallDesktopOnly, [switch] $Repair,
    [ValidateSet('empty','kept','repair')] [string] $ExpectedState, [string] $OldVersion)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
# Only the disposable Actions job has permission to open a live wizard.
if ($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_OS -cne 'Windows' -or
    $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or $env:RUNNER_ARCH -cne 'X64' -or
    ![Environment]::Is64BitProcess -or ![OperatingSystem]::IsWindows()) {
    throw 'MSI wizard checks require a GitHub-hosted Windows x64 runner.'
}
$msi = Get-Item -LiteralPath $Path
if ($msi.PSIsContainer -or $msi.Name -cnotmatch '^noctlume-\d+\.\d+\.\d+-x64\.msi$') {
    throw 'Expected a noctlume x64 MSI.'
}
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

# Capture the installer HWND on the isolated runner. Never read the desktop,
# other applications or clipboard, even when a dialog is covered.
Add-Type -AssemblyName System.Drawing
if (!('Noctlume.MsiFrame' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace Noctlume {
    public static class MsiFrame {
        [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint which);
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
        [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out Rect bounds);
        [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
        [StructLayout(LayoutKind.Sequential)] struct Rect { public int left, top, right, bottom; }
        public static IntPtr Root(IntPtr button, uint pid, out int width, out int height) {
            var h = GetAncestor(button, 2);
            width = height = 0;
            if (h == IntPtr.Zero || GetWindowThreadProcessId(h, out var owner) == 0 || owner != pid ||
                !GetWindowRect(h, out var bounds)) return IntPtr.Zero;
            width = bounds.right - bounds.left;
            height = bounds.bottom - bounds.top;
            return h;
        }
        public static bool Capture(IntPtr h, uint pid, IntPtr dc) {
            return GetWindowThreadProcessId(h, out var owner) != 0 && owner == pid && PrintWindow(h, dc, 2);
        }
    }
}
'@
}

function Save-WizardFrame([string] $File, [AutomationElement] $Control) {
    $width = $height = 0
    $window = [Noctlume.MsiFrame]::Root($Control.Current.NativeWindowHandle, $wizard.Id, [ref]$width, [ref]$height)
    if (!$window -or $width -lt 250 -or $height -lt 180 -or $width -gt 3000 -or $height -gt 2400) {
        Write-Warning "No installer window for $File."
        return
    }
    $folder = Join-Path (Split-Path -Parent $PSScriptRoot) '.cache/msi-dialogs'
    [void][IO.Directory]::CreateDirectory($folder)
    $image = [Drawing.Bitmap]::new($width, $height, [Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $canvas = [Drawing.Graphics]::FromImage($image)
    try {
        $dc = $canvas.GetHdc()
        try { $ok = [Noctlume.MsiFrame]::Capture($window, $wizard.Id, $dc) }
        finally { $canvas.ReleaseHdc($dc) }
        if ($ok) {
            $image.Save((Join-Path $folder "$File.png"), [Drawing.Imaging.ImageFormat]::Png)
        } else { Write-Warning "Windows did not return an installer frame for $File." }
    } finally { $canvas.Dispose(); $image.Dispose() }
}

# Use accessible names within the launched process only. Do not send keystrokes or
# click screen coordinates. The second pass installs with just the desktop shortcut.
function Find-WizardControl([string] $Label, [ControlType] $Type, [bool] $Enabled = $true) {
    $deadline = [DateTime]::UtcNow.AddSeconds(35)
    $filter = [PropertyCondition]::new([AutomationElement]::ControlTypeProperty, $Type)
    do {
        if ($wizard.HasExited) { throw "Wizard exited before $Label, code $($wizard.ExitCode)." }
        try {
            $windows = [AutomationElement]::RootElement.FindAll([TreeScope]::Children, $processFilter)
            foreach ($window in $windows) {
                foreach ($item in $window.FindAll([TreeScope]::Descendants, $filter)) {
                    $state = $item.Current
                    $name = $state.Name.Replace('&', '').Trim()
                    if ($state.IsEnabled -eq $Enabled -and !$state.IsOffscreen -and
                        ($name -ceq $Label -or ($Label -ceq 'OK' -and $name -in @('OK', 'ОК')))) {
                        return $item
                    }
                }
            }
        } catch [ElementNotAvailableException] {
            # The previous dialog was replaced between enumeration and lookup.
        }
        Start-Sleep -Milliseconds 150
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "Wizard control unavailable: $Label"
}

function Invoke-WizardButton([ValidateSet('Прочитать лицензию','Вернуться к установке','Установить','Готово','Отмена','Да','Назад','Восстановить','Удалить','OK','Проверить установку','Понятно','Закрыть')] [string] $Name) {
    $button = Find-WizardControl $Name ([ControlType]::Button)
    $button.GetCurrentPattern([InvokePattern]::Pattern).Invoke()
    Start-Sleep -Milliseconds 300
}

function Assert-WizardChoice([string] $Name, [bool] $Checked, [switch] $Toggle) {
    $box = Find-WizardControl $Name ([ControlType]::CheckBox)
    $pattern = $box.GetCurrentPattern([TogglePattern]::Pattern)
    $expected = if ($Checked) { [ToggleState]::On } else { [ToggleState]::Off }
    if ($pattern.Current.ToggleState -ne $expected) { throw "Unexpected checkbox state: $Name" }
    if ($Toggle) {
        $pattern.Toggle()
        Start-Sleep -Milliseconds 250
        if ($pattern.Current.ToggleState -eq $expected) { throw "Checkbox did not change: $Name" }
    }
}

$start = [Diagnostics.ProcessStartInfo]::new((Join-Path $env:SystemRoot 'System32\msiexec.exe'))
$start.UseShellExecute = $false
foreach ($arg in @('/i', $msi.FullName, '/norestart')) { $start.ArgumentList.Add($arg) }
if ($ExpectedState) {
    # Trigger an authored launch condition before any writes. Check the real
    # failure UI and its independent inspection of the current installation.
    $start.ArgumentList.Add('STARTMENU_SHORTCUT=2')
}
$wizard = [Diagnostics.Process]::Start($start)
try {
    $processFilter = [PropertyCondition]::new([AutomationElement]::ProcessIdProperty, [int]$wizard.Id)
    if ($ExpectedState) {
        Invoke-WizardButton 'OK'
        $inspect = Find-WizardControl 'Проверить установку' ([ControlType]::Button)
        Save-WizardFrame '07-failure' $inspect
        Invoke-WizardButton 'Проверить установку'
        $done = Find-WizardControl 'Понятно' ([ControlType]::Button)
        Save-WizardFrame "08-state-$ExpectedState" $done
        $message = switch ($ExpectedState) {
            'empty' { 'Файл плеера и регистрация MSI отсутствуют. Закройте мастер и установите noctlume заново.' }
            'kept' { "Прежняя версия $OldVersion сохранилась. Версия файла плеера совпадает с версией в Windows." }
            'repair' { "Windows видит версию $OldVersion, но подтвердить файл плеера не удалось. Откройте MSI этой версии и выберите «Восстановить»." }
        }
        [void](Find-WizardControl $message ([ControlType]::Text))
        Invoke-WizardButton 'Понятно'
        Invoke-WizardButton 'Закрыть'
        if (!$wizard.WaitForExit(20000) -or $wizard.ExitCode -ne 1603) { throw 'Expected MSI failure code 1603.' }
        if (Get-Process -Name noctlume -ErrorAction Ignore) { throw 'Inspection launched a player.' }
        Write-Output "PASS failed installation, independently verified state $ExpectedState"
        return
    }
    if ($Repair) {
        $button = Find-WizardControl 'Восстановить' ([ControlType]::Button)
        Save-WizardFrame '05-maintenance' $button
        # The first click must lead to confirmation. Back must leave the app installed.
        Invoke-WizardButton 'Удалить'
        Invoke-WizardButton 'Назад'
        Invoke-WizardButton 'Восстановить'
        [void](Find-WizardControl 'Назад' ([ControlType]::Button))
        Invoke-WizardButton 'Восстановить'
        $done = Find-WizardControl 'Готово' ([ControlType]::Button)
        Save-WizardFrame '06-repaired' $done
        Invoke-WizardButton 'Готово'
        if (!$wizard.WaitForExit(20000) -or $wizard.ExitCode -ne 0) { throw 'MSI repair failed.' }
        Write-Output 'PASS maintenance, removal confirmation, Back and repair'
        return
    }

    $menu = 'В меню «Пуск»'
    $desktop = 'На рабочем столе'
    $agreement = 'Я принимаю условия GNU GPL v3'
    $license = Find-WizardControl 'Прочитать лицензию' ([ControlType]::Button)
    if (!$InstallDesktopOnly) { Save-WizardFrame '01-setup' $license }
    [void](Find-WizardControl 'Установить' ([ControlType]::Button) $false)
    Assert-WizardChoice $agreement $false
    Assert-WizardChoice $menu $true -Toggle
    Assert-WizardChoice $desktop $false -Toggle

    Invoke-WizardButton 'Прочитать лицензию'
    $print = Find-WizardControl 'Печать' ([ControlType]::Button)
    if (!$InstallDesktopOnly) { Save-WizardFrame '02-license' $print }
    Invoke-WizardButton 'Вернуться к установке'
    Assert-WizardChoice $menu $false
    Assert-WizardChoice $desktop $true
    Assert-WizardChoice $agreement $false -Toggle
    $install = Find-WizardControl 'Установить' ([ControlType]::Button)
    if ($InstallDesktopOnly) {
        Save-WizardFrame '03-selected' $install
        Invoke-WizardButton 'Установить'
        $open = Find-WizardControl 'Открыть noctlume' ([ControlType]::Button)
        Save-WizardFrame '04-finish' $open
        Invoke-WizardButton 'Готово'
        if (!$wizard.WaitForExit(20000) -or $wizard.ExitCode -ne 0) { throw 'MSI wizard did not complete.' }
        if (Get-Process -Name noctlume -ErrorAction Ignore) { throw 'Finish launched the player without consent.' }
        Write-Output 'PASS interactive installation and explicit launch option, no automatic launch'
        return
    }
    Assert-WizardChoice $agreement $true -Toggle
    [void](Find-WizardControl 'Установить' ([ControlType]::Button) $false)
    Invoke-WizardButton 'Отмена'
    Invoke-WizardButton 'Да'
    Invoke-WizardButton 'Готово'
    if (!$wizard.WaitForExit(20000) -or $wizard.ExitCode -ne 1602) { throw 'MSI wizard did not report user cancellation.' }
    Write-Output 'PASS single-page wizard, license gate, preserved shortcut choices and cancellation'
} finally {
    if (!$wizard.HasExited) { [void]$wizard.CloseMainWindow() }
    $wizard.Dispose()
}
