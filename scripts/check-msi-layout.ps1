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
    Read-InstallerRows Dialog Dialog,Width,Height,Control_First,Control_Default,Control_Cancel | ForEach-Object { $dialogs[$_.Dialog] = $_ }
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
    Write-Output 'PASS MSI dialog bounds, license, progress routing and launch only by explicit click'
} finally {
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($database)
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($installer)
}
