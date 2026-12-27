#Requires -Version 7.0
using namespace System.Windows.Automation
[CmdletBinding()]
param([Parameter(Mandatory)] [string] $Path, [switch] $InstallDesktopOnly)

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

# Use accessible names within the launched process only. Do not send keystrokes or
# click screen coordinates. The second pass installs with just the desktop shortcut.
function Find-WizardControl([string] $Label, [ControlType] $Type) {
    $deadline = [DateTime]::UtcNow.AddSeconds(35)
    $filter = [PropertyCondition]::new([AutomationElement]::ControlTypeProperty, $Type)
    do {
        if ($wizard.HasExited) { throw "Wizard exited before $Label, code $($wizard.ExitCode)." }
        try {
            $windows = [AutomationElement]::RootElement.FindAll([TreeScope]::Children, $processFilter)
            foreach ($window in $windows) {
                foreach ($item in $window.FindAll([TreeScope]::Descendants, $filter)) {
                    $state = $item.Current
                    if ($state.IsEnabled -and !$state.IsOffscreen -and $state.Name.Replace('&', '').Trim() -ceq $Label) {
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

function Invoke-WizardButton([ValidateSet('Далее','Назад','Отмена','Да','Готово','Установить')] [string] $Name) {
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
$wizard = [Diagnostics.Process]::Start($start)
try {
    $processFilter = [PropertyCondition]::new([AutomationElement]::ProcessIdProperty, [int]$wizard.Id)
    $menu = 'Создать ярлык в меню «Пуск»'
    $desktop = 'Создать ярлык на рабочем столе'
    Invoke-WizardButton 'Далее'
    Assert-WizardChoice 'Я принимаю условия лицензионного соглашения' $false -Toggle
    Invoke-WizardButton 'Далее'
    Assert-WizardChoice $menu $true -Toggle
    Assert-WizardChoice $desktop $false -Toggle
    Invoke-WizardButton 'Далее'
    [void](Find-WizardControl 'Установить' ([ControlType]::Button))
    Invoke-WizardButton 'Назад'
    Assert-WizardChoice $menu $false
    Assert-WizardChoice $desktop $true
    if ($InstallDesktopOnly) {
        Invoke-WizardButton 'Далее'
        Invoke-WizardButton 'Установить'
        Invoke-WizardButton 'Готово'
        if (!$wizard.WaitForExit(20000) -or $wizard.ExitCode -ne 0) { throw 'MSI wizard did not complete.' }
        Write-Output 'PASS interactive installation through the Russian wizard'
        return
    }
    Invoke-WizardButton 'Отмена'
    Invoke-WizardButton 'Да'
    Invoke-WizardButton 'Готово'
    if (!$wizard.WaitForExit(20000) -or $wizard.ExitCode -ne 1602) { throw 'MSI wizard did not report user cancellation.' }
    Write-Output 'PASS Russian wizard, license, default shortcuts, both toggles, confirmation, Back and cancellation'
} finally {
    if (!$wizard.HasExited) { [void]$wizard.CloseMainWindow() }
    $wizard.Dispose()
}
