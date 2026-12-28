#Requires -Version 7.0
# Read-only inspection of the linked MSI. Do not start Windows Installer.
[CmdletBinding()]
param([Parameter(Mandatory)] [string] $Path)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$installer = New-Object -ComObject WindowsInstaller.Installer
$database = $installer.OpenDatabase((Get-Item -LiteralPath $Path).FullName, 0)
function Read-InstallerRows([string] $Table, [string[]] $Fields) {
    $escaped = ($Fields | ForEach-Object { [char]96 + $_ + [char]96 }) -join ', '
    $view = $database.OpenView(('SELECT {0} FROM {1}' -f $escaped, $Table))
    try {
        [void]$view.Execute()
        while ($record = $view.Fetch()) {
            try {
                $values = @{}
                for ($i = 0; $i -lt $Fields.Length; $i++) {
                    $values[$Fields[$i]] = $record.StringData($i + 1)
                }
                [pscustomobject]$values
            } finally { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($record) }
        }
    } finally { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view) }
}
try {
    $sequence = @{}
    Read-InstallerRows InstallUISequence Action,Condition,Sequence | ForEach-Object { $sequence[$_.Action] = $_ }
    if (!$sequence.ContainsKey('NoctlumeSetupDlg') -or !$sequence.ContainsKey('NoctlumeFinishDlg') -or
        !$sequence.ContainsKey('NoctlumeProgressDlg') -or !$sequence.ContainsKey('ProgressDlg') -or
        $sequence.NoctlumeSetupDlg.Condition -cne 'NOT Installed' -or
        $sequence.NoctlumeFinishDlg.Sequence -ne '-1' -or
        $sequence.NoctlumeProgressDlg.Condition -cne 'NOT RESUME AND NOT PATCH' -or
        $sequence.ProgressDlg.Condition -cne 'RESUME OR PATCH') {
        throw 'Incorrect setup, progress or exit sequence.'
    }

    $start = @(Read-InstallerRows CustomAction Action,Type,Source | Where-Object Action -CEQ 'OpenNoctlume')
    $events = @(Read-InstallerRows ControlEvent Dialog_,Control_,Event,Argument,Condition)
    $probe = @(Read-InstallerRows CustomAction Action,Type,Source,Target | Where-Object Action -CEQ 'InspectInstallation')
    $inspect = @($events | Where-Object Argument -CEQ 'InspectInstallation')
    if ($probe.Count -ne 1 -or $probe[0].Source -cne 'NoctlumeInspector' -or
        $probe[0].Type -ne '65' -or $probe[0].Target -cne 'CheckInstalledState' -or
        $sequence.ContainsKey('InspectInstallation') -or
        (Read-InstallerRows InstallExecuteSequence Action | Where-Object Action -CEQ 'InspectInstallation') -or
        $inspect.Count -ne 1 -or $inspect[0].Event -cne 'DoAction' -or
        $inspect[0].Dialog_ -cne 'NoctlumeFailureDlg' -or $inspect[0].Control_ -cne 'Inspect' -or
        $inspect[0].Condition -cne 'UILevel = 5') {
        throw 'Installation state can only be inspected from the failure dialog.'
    }
    $launch = @($events | Where-Object Argument -CEQ 'OpenNoctlume')
    if ($start.Count -ne 1 -or $start[0].Source -cne 'PlayerExe' -or $start[0].Type -ne '210' -or
        $sequence.ContainsKey('OpenNoctlume') -or
        (Read-InstallerRows InstallExecuteSequence Action | Where-Object Action -CEQ 'OpenNoctlume') -or
        $launch.Count -ne 1 -or $launch[0].Event -cne 'DoAction' -or
        $launch[0].Dialog_ -cne 'NoctlumeFinishDlg' -or $launch[0].Control_ -cne 'Open' -or
        $launch[0].Condition -notmatch 'NoctlumeInteractiveInstall AND UILevel = 5 AND NOT Installed') {
        throw 'Player launch must require a deliberate click after a full UI installation.'
    }
    $dialogs = @{}
    Read-InstallerRows Dialog Dialog,Title,Width,Height,Control_First,Control_Default,Control_Cancel | ForEach-Object { $dialogs[$_.Dialog] = $_ }
    $finish = $dialogs.NoctlumeFinishDlg
    if ($finish.Control_First -ne 'Finish' -or $finish.Control_Default -ne 'Finish' -or $finish.Control_Cancel -ne 'Finish') {
        throw 'Default finish or cancel could start the player.'
    }
    $controls = @(Read-InstallerRows Control Dialog_,Control,Type,X,Y,Width,Height,Text | Where-Object Dialog_ -Like 'Noctlume*')
    foreach ($item in $controls) {
        $bounds = $dialogs[$item.Dialog_]
        if ([int]$item.X + [int]$item.Width -gt [int]$bounds.Width -or
            [int]$item.Y + [int]$item.Height -gt [int]$bounds.Height) {
            throw "Control outside installer dialog: $($item.Dialog_) $($item.Control)"
        }
    }
    $license = @($controls | Where-Object Control -CEQ 'LicenseText')
    if ($license.Count -ne 1 -or $license[0].Type -cne 'ScrollableText' -or
        $license[0].Text -notmatch 'GNU GENERAL PUBLIC LICENSE' -or $license[0].Text -notmatch 'END OF TERMS AND CONDITIONS') {
        throw 'Expected a readable copy of the GPL in the license dialog.'
    }
    $upgrade = $controls | Where-Object Control -CEQ 'UpgradeVersion'
    $success = $controls | Where-Object Control -CEQ 'AfterUpgrade'
    if ($upgrade.Text -notmatch '\[SAVED_VERSION\].*\[ProductVersion\].*\d+ МиБ' -or
        $success.Text -notmatch 'Профили, плейлисты' -or
        $sequence.NoctlumeFailureDlg.Sequence -ne '-3' -or
        !($controls | Where-Object { $_.Control -ceq 'Recovery' -and $_.Text -like '*Восстановить*' })) {
        throw 'Missing upgrade summary, profile retention or recovery instructions.'
    }
    $progress = @{}
    Read-InstallerRows ActionText Action,Description | ForEach-Object { $progress[$_.Action] = $_.Description }
    foreach ($action in 'InstallFiles','RemoveFiles','InstallValidate','InstallFinalize','CreateShortcuts','Rollback') {
        if ($progress[$action] -notmatch '[а-яА-Я]') {throw "Missing installer progress message for $action."}
    }

    # Confirm the public name in the linked package, keeping the upgrade identifiers stable.
    $properties = @{}
    Read-InstallerRows Property Property,Value | ForEach-Object { $properties[$_.Property] = $_.Value }
    if ($properties.ProductName -cne 'Luma' -or
        $properties.ARPURLINFOABOUT -cne 'https://github.com/kyomi-ml/Luma' -or
        $properties.ARPHELPLINK -cne 'https://github.com/kyomi-ml/Luma/blob/main/installer/README.md') {
        throw 'Incorrect Luma display name or support links in Windows Installed Apps.'
    }
    foreach ($dialog in $dialogs.Values) {
        if ($dialog.Dialog -like 'Noctlume*' -and $dialog.Title -cnotmatch '\bLuma\b') {
            throw "Incorrect branding in the $($dialog.Dialog) dialog title."
        }
    }
    $links = @(Read-InstallerRows Shortcut Shortcut,Directory_,Name,Description,Target)
    if ($links.Count -ne 2 -or
        !($links | Where-Object { $_.Shortcut -ceq 'PlayerShortcut' -and $_.Directory_ -ceq 'ProgramMenuFolder' }) -or
        !($links | Where-Object { $_.Shortcut -ceq 'DesktopShortcut' -and $_.Directory_ -ceq 'DesktopFolder' })) {
        throw 'Expected only the Start menu and desktop shortcuts.'
    }
    foreach ($link in $links) {
        # MSI stores a file name as either the long name or short|long.
        if (($link.Name -split '\|')[-1] -cne 'Luma' -or $link.Description -cne 'Музыкальный плеер Luma' -or
            $link.Target -cne '[NoctlumeDir]noctlume.exe') {
            throw "Incorrect shortcut label, description or target for $($link.Shortcut)."
        }
    }
    Write-Output 'PASS Luma product, support links and Start menu/desktop shortcut names'

    # Autostart is opted into from the player, never by opening or repairing the MSI.
    # The sole Run value removal must be restricted to an exact owned path on full
    # uninstall. Do not remove a foreign command or reset this choice on upgrade.
    $execute = @{}
    Read-InstallerRows InstallExecuteSequence Action,Condition,Sequence | ForEach-Object { $execute[$_.Action] = $_ }
    $cleanup = $execute.SetNoctlumeStartupKey
    $conditions = $cleanup.Condition
    $runKey = 'Software\Microsoft\Windows\CurrentVersion\Run'
    $registry = @(Read-InstallerRows Registry Registry,Root,Key,Name,Value)
    $marker = @($registry | Where-Object Registry -CEQ 'StartupOwnership')
    $setters = @{}
    Read-InstallerRows CustomAction Action,Type,Source,Target | ForEach-Object { $setters[$_.Action] = $_ }
    if (($registry | Where-Object Key -EQ $runKey) -or
        $properties.NoctlumeStartupKey -cne 'Software\kyomi-ml\noctlume\MSI\Cleanup' -or
        $marker.Count -ne 1 -or $marker[0].Root -ne '1' -or $marker[0].Key -cne '[NoctlumeStartupKey]' -or
        $marker[0].Name -cne 'noctlume (MSI)' -or
        $setters.SetNoctlumeExpectedStartup.Target -cne '"[LocalAppDataFolder]Programs\noctlume MSI\noctlume.exe"' -or
        $setters.SetNoctlumeStartupKey.Type -ne '51' -or $setters.SetNoctlumeStartupKey.Target -cne $runKey -or
        [int]$cleanup.Sequence -ne ([int]$execute.RemoveRegistryValues.Sequence-1) -or
        $conditions -cne 'Installed AND REMOVE = "ALL" AND $Player = 2 AND NOT REINSTALL AND NOT UPGRADINGPRODUCTCODE AND NoctlumeExpectedStartup AND NOCTLUME_REGISTERED_STARTUP = NoctlumeExpectedStartup') {
        throw 'Unsafe startup registration or removal condition.'
    }
    Write-Output 'PASS MSI upgrade summary, progress, repair guidance and scoped startup cleanup conditions'
    Write-Output 'PASS MSI dialog bounds, license, progress routing and launch only by explicit click'
} finally {
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($database)
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($installer)
}
