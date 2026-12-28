#Requires -Version 7.0
[CmdletBinding(DefaultParameterSetName='Digest')]
param(
    [Parameter(Mandatory)] [string] $Path,
    [Parameter(Mandatory, ParameterSetName='Digest')] [ValidatePattern('^[a-fA-F0-9]{64}$')] [string] $ExpectedSha256,
    [Parameter(Mandatory, ParameterSetName='File')] [string] $Portable,
    [switch] $CheckPlayer,
    [switch] $CheckIntegration,
    [switch] $CheckWizard,
    [string] $Previous
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

# The test removes the installed executable to exercise Windows Installer repair.
# Run only on a fresh, disposable GitHub-hosted Windows x64 runner.
if ($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_OS -cne 'Windows' -or
    $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or $env:RUNNER_ARCH -cne 'X64' -or
    ![Environment]::Is64BitProcess -or ![OperatingSystem]::IsWindows()) {
    throw 'MSI lifecycle checks require a GitHub-hosted Windows x64 runner.'
}

$msi = Get-Item -LiteralPath $Path
if ($msi.Name -cnotmatch '^Luma-(\d+\.\d+\.\d+)-x64\.msi$' -or
    $msi.PSIsContainer -or $msi.Length -le 0) {
    throw 'Expected a Luma x64 MSI.'
}
$version = $Matches[1]
$expected = if ($PSCmdlet.ParameterSetName -eq 'File') {
    $source = Get-Item -LiteralPath $Portable
    if ($source.PSIsContainer -or $source.Extension -ine '.exe' -or $source.Length -le 0) { throw 'Expected the original player EXE.' }
    (Get-FileHash -LiteralPath $source.FullName -Algorithm SHA256).Hash
} else { $ExpectedSha256.ToUpperInvariant() }
$installer = New-Object -ComObject WindowsInstaller.Installer

function Read-MsiProperties {
    $database = $installer.GetType().InvokeMember('OpenDatabase', 'InvokeMethod', $null, $installer, @($msi.FullName, 0))
    try {
        $sql = 'SELECT `Property`, `Value` FROM `Property`'
        $view = $database.GetType().InvokeMember('OpenView', 'InvokeMethod', $null, $database, @($sql))
        try {
            [void]$view.GetType().InvokeMember('Execute', 'InvokeMethod', $null, $view, $null)
            $properties = @{}
            while ($record = $view.GetType().InvokeMember('Fetch', 'InvokeMethod', $null, $view, $null)) {
                $name = $record.GetType().InvokeMember('StringData', 'GetProperty', $null, $record, @(1))
                $properties[$name] = $record.GetType().InvokeMember('StringData', 'GetProperty', $null, $record, @(2))
                [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($record)
            }
            return $properties
        } finally {
            [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
        }
    } finally {
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($database)
    }
}

$properties = Read-MsiProperties
if ($properties.ProductName -cne 'Luma' -or $properties.ProductVersion -cne $version -or
    $properties.NoctlumePayloadSha256 -ine $expected -or $properties.ProductLanguage -cne '1049' -or
    $properties.Manufacturer -cne 'kyomi-ml' -or $properties.UpgradeCode -ine '{1104BF22-FD48-461F-9369-9BD1D4B2887C}') {
    throw 'The MSI product or version does not match the release.'
}
$product = [Guid]::ParseExact($properties.ProductCode, 'B').ToString('B').ToUpperInvariant()
$upgrade = [Guid]::ParseExact($properties.UpgradeCode, 'B').ToString('B').ToUpperInvariant()
$folder = Join-Path $env:LOCALAPPDATA 'Programs\noctlume MSI'
$app = Join-Path $folder 'noctlume.exe'
$linkFile = "$($properties.ProductName).lnk"
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) $linkFile
$desktop = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) $linkFile
$oldMenu = Join-Path ([Environment]::GetFolderPath('Programs')) 'noctlume (MSI).lnk'
$oldDesktop = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'noctlume (MSI).lnk'
$key = 'HKCU:\Software\kyomi-ml\noctlume\MSI'
$untouched = @(
    (Join-Path $env:LOCALAPPDATA 'nosociety-music')
    (Join-Path $env:LOCALAPPDATA 'Programs\noctlume')
    $oldMenu
    $oldDesktop
    (Join-Path ([Environment]::GetFolderPath('CommonPrograms')) $linkFile)
    (Join-Path ([Environment]::GetFolderPath('CommonDesktopDirectory')) $linkFile)
    (Join-Path ([Environment]::GetFolderPath('Startup')) $linkFile)
    (Join-Path ([Environment]::GetFolderPath('CommonStartup')) $linkFile)
    (Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'noctlume (MSI).lnk')
    (Join-Path ([Environment]::GetFolderPath('CommonDesktopDirectory')) 'noctlume (MSI).lnk')
    (Join-Path ([Environment]::GetFolderPath('Startup')) 'noctlume (MSI).lnk')
    (Join-Path ([Environment]::GetFolderPath('CommonStartup')) 'noctlume (MSI).lnk')
    'HKLM:\Software\kyomi-ml\noctlume'
)

function Assert-NoMsiRegistration {
    $state = $installer.GetType().InvokeMember('ProductState', 'GetProperty', $null, $installer, @($product))
    $related = $installer.GetType().InvokeMember('RelatedProducts', 'GetProperty', $null, $installer, @($upgrade))
    if ($state -ne -1 -or @($related).Count -ne 0) {
        throw 'Found an installed or advertised product in the Luma upgrade family.'
    }
}

function Assert-Absent([string[]] $Paths) {
    foreach ($item in $Paths) {
        if (Test-Path -LiteralPath $item) { throw 'Unexpected noctlume files or registry keys detected.' }
    }
}

function Invoke-MsiCheck([string] $Operation, [string] $Target, [string] $Options = '') {
    $log = Join-Path $env:RUNNER_TEMP ("noctlume-" + [Guid]::NewGuid().ToString('N') + '.log')
    try {
        $arguments = '/{0} "{1}" /qn /norestart /Lwe "{2}" {3}' -f $Operation, $Target, $log, $Options
        $process = Start-Process -FilePath (Join-Path $env:SystemRoot 'System32\msiexec.exe') -ArgumentList $arguments `
            -WindowStyle Hidden -PassThru -Wait
        if ($process.ExitCode -ne 0) {
            # Do not expose paths, command lines or MSI property values in Actions logs.
            $codes = if (Test-Path -LiteralPath $log) {
                (Select-String -LiteralPath $log -Pattern '\bError\s+(\d{3,5})\b' | ForEach-Object {
                    $_.Matches[0].Groups[1].Value
                } | Sort-Object -Unique) -join ','
            }
            throw "MSI /$Operation failed with exit code $($process.ExitCode) and error codes [$codes]."
        }
    } finally {
        if (Test-Path -LiteralPath $log) { Remove-Item -LiteralPath $log }
    }
}

function Assert-Link([string] $Name, [string] $LinkPath, [bool] $Selected) {
    $markers = (Get-Item -LiteralPath $key).GetValueNames()
    if (!$Selected) {
        Assert-Absent @($LinkPath)
        if ($markers -contains $Name) { throw "Unexpected shortcut marker $Name." }
        return
    }
    if ((Get-ItemPropertyValue -LiteralPath $key -Name $Name) -cne '1') { throw "Unexpected shortcut state $Name." }
    if ((Get-Item -LiteralPath $LinkPath).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw 'Unexpected reparse point at shortcut.'
    }
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($LinkPath)
    try {
        if ($link.TargetPath -ine $app -or $link.Arguments -or $link.WorkingDirectory.TrimEnd('\') -ine $folder) {
            throw "Incorrect $Name shortcut."
        }
    } finally {
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($link)
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($shell)
    }
}

function Assert-Installation([bool] $StartMenu = $true, [bool] $OnDesktop = $false) {
    Assert-Absent $untouched
    $registeredName = $installer.GetType().InvokeMember('ProductInfo', 'GetProperty', $null, $installer, @($product, 'InstalledProductName'))
    if ($registeredName -cne $properties.ProductName) { throw 'Incorrect installed application name.' }
    $assignment = $installer.GetType().InvokeMember('ProductInfo', 'GetProperty', $null, $installer, @($product, 'AssignmentType'))
    if ($assignment -cne '0') { throw 'Expected a per-user installation.' }
    foreach ($item in @($folder, $app)) {
        if ((Get-Item -LiteralPath $item).Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw 'Unexpected reparse point in the MSI installation.'
        }
    }
    if ((Get-FileHash -LiteralPath $app -Algorithm SHA256).Hash -cne $expected) {
        throw 'The installed executable does not match the independently supplied SHA-256.'
    }
    $installedVersion = Get-ItemPropertyValue -LiteralPath $key -Name Version
    if ($installedVersion -isnot [string] -or $installedVersion -cne $version) {
        throw 'The per-user version marker differs from the release.'
    }
    if ((Get-ItemPropertyValue -LiteralPath $key -Name ShortcutChoices) -cne '1') { throw 'Missing shortcut preferences.' }
    Assert-Link 'StartMenu' $menu $StartMenu
    Assert-Link 'Desktop' $desktop $OnDesktop
    foreach ($runKey in @('HKCU:\Software\Microsoft\Windows\CurrentVersion\Run','HKCU:\Software\Microsoft\Windows\CurrentVersion\RunOnce')) {
        if ((Test-Path -LiteralPath $runKey) -and ((Get-Item -LiteralPath $runKey).GetValueNames() -match 'noctlume|^Luma\b')) {
            throw 'Unexpected startup registration.'
        }
    }
}

Assert-Absent ($untouched + @($folder, $menu, $desktop, 'HKCU:\Software\kyomi-ml\noctlume'))
Assert-NoMsiRegistration
if ($CheckWizard) {
    & (Join-Path $PSScriptRoot 'check-msi-wizard.ps1') -Path $msi.FullName -ExpectedState empty
    Assert-NoMsiRegistration
    Assert-Absent ($untouched + @($folder, $menu, $desktop, $key))
    & (Join-Path $PSScriptRoot 'check-msi-wizard.ps1') -Path $msi.FullName
    Assert-NoMsiRegistration
    Assert-Absent ($untouched + @($folder, $menu, $desktop, $key))
    & (Join-Path $PSScriptRoot 'check-msi-wizard.ps1') -Path $msi.FullName -InstallDesktopOnly
    try {
        Assert-Installation $false $true
        Write-Output 'PASS desktop-only shortcut selected through the wizard and verified on disk'
        Remove-Item -LiteralPath $desktop
        & (Join-Path $PSScriptRoot 'check-msi-wizard.ps1') -Path $msi.FullName -Repair
        Assert-Installation $false $true
        Write-Output 'PASS maintenance restored the selected shortcut only'
    } finally {
        Invoke-MsiCheck x $product
    }
    Assert-NoMsiRegistration
    Assert-Absent ($untouched + @($app, $menu, $desktop, $key))
}
$token = [Guid]::NewGuid().ToString('N')
$neighbor = Join-Path $folder "unrelated-$token.txt"

function Test-InstalledPlayer([string] $Phase, [string] $PlayerVersion) {
    if (!$CheckPlayer) { return }
    pwsh -NoProfile -File (Join-Path $PSScriptRoot 'check-installed-ui.ps1') -Exe $app -Version $PlayerVersion -Profile "installer-$token" -Phase $Phase
    if ($LASTEXITCODE) { throw "Installed player test failed on $Phase." }
}

$phase = 'first'
$desktopOnly = $false
if ($Previous) {
    $prior = Get-Item -LiteralPath $Previous
    $known = @{
        'noctlume-2.1.0-x64.msi' = @('2.1.0', 'b548add1ac1ed6cfd017abc00dd1bc21b2014c10986313bee4876105889c5dfb', 'fd6a340c7f6d325026ea731910217dbe02eeed4983e2dc7f64dd2f3bd02309ef')
        'noctlume-2.1.1-x64.msi' = @('2.1.1', '82467eca48a8d07d26ddf26bd78dbf107decf88d472c4c411a81dbb19d085593', 'a1f4e8661059a47644e0dfc27ab6a27ead7aa0ca8518a602b64ff4b4dddc6221')
        'noctlume-3.0.0-x64.msi' = @('3.0.0', 'd0c78432a4f3c1340abe94a43edd935faf0d2f7f893abb66de38e3c0081b1981', 'bb34ae7d5b4e3667b5104d31c2050bbeb05945607ab22a4a6e3d08510c42756a')
        'noctlume-3.0.1-x64.msi' = @('3.0.1', 'db9cddf1b640756a945ab0dd822b1771d10e5ed2ab798158556ade5d8de777f2', 'dc1ace048483d65990301339c082eb897ee8eca63db22add4a838ccb25be2511')
        'noctlume-3.0.2-x64.msi' = @('3.0.2', '1927ee3d2e6229e1f46ce8bed4144fc7291f6bbdf674a6bb4b38add49424db8f', 'd7389f6e2fd4b967abf96aaba529e576fa7fb3e9748280e84a109663c1a39f97')
        'noctlume-3.1.0-x64.msi' = @('3.1.0', 'f0141e0d5b77a970439d4168a451b137cdd2cf0816ffe254f7f5b43581d786c7', '742dc6a99c1a06a9e77411ca903708fcf480b9afd6ba51e4df88e638d017d6d9')
        'noctlume-3.1.1-x64.msi' = @('3.1.1', '719a304aaf1735486b74b8cc1da34beff285c64078f7b4aba993b60422a2fe20', '804575ef4f6385a0d8be5bb06267b07467f58bcc1e016690737119d054ca4aab')
        'noctlume-3.2.0-x64.msi' = @('3.2.0', 'c7e34f0954d4a4481845cfca102b17df0384ec5aa5e834ac50e5244a49b5bea6', 'eafd26a87b46cae32fbbff270d2da007584f9e7d0616fa0afd349d773c6f00f3')
        'noctlume-3.2.1-x64.msi' = @('3.2.1', 'fda152e55965a29f57ee03cd045cf8c926928c5c1a2ddb35a634c6d74e851e92', 'fe843ba05ff0ab79cbe2812e98bd0c081602e8edf1306a0b8903f3a8564908a6')
        'Luma-3.2.2-x64.msi' = @('3.2.2', '80a89ad8966d78c242fed18eb5b06a84787ff24fc68c4e9de96600419f22759e', 'd0573df7f33d8c7c129cf9bfcde0ce0ee2e18f173ffb65f1a0f24759e8156c25')
    }
    $base = $known[$prior.Name]
    if (!$base -or [version]$version -le [version]$base[0] -or (Get-FileHash -LiteralPath $prior.FullName).Hash -ine $base[1]) {
        throw 'Expected an upgrade from a known older MSI.'
    }
    $desktopOnly = $base[0] -ceq '3.0.1'
    if ($desktopOnly) {
        Invoke-MsiCheck i $prior.FullName 'STARTMENU_SHORTCUT=0 DESKTOP_SHORTCUT=1'
        if ((Get-ItemPropertyValue -LiteralPath $key -Name ShortcutChoices) -cne '1') {
            throw 'The previous MSI did not save its shortcut preferences.'
        }
        Assert-Link 'StartMenu' $oldMenu $false
        Assert-Link 'Desktop' $oldDesktop $true
        Write-Output 'PASS 3.0.1 saved the desktop-only choice before upgrade'
    } else {
        Invoke-MsiCheck i $prior.FullName
        if ([version]$base[0] -ge [version]'3.2.2') {
            Assert-Absent @($oldMenu, $oldDesktop)
            Assert-Link 'StartMenu' $menu $true
            Assert-Link 'Desktop' $desktop $false
        } else {
            Assert-Absent @($oldDesktop, $menu, $desktop)
            if (!(Test-Path -LiteralPath $oldMenu -PathType Leaf)) { throw 'Missing original Start menu shortcut.' }
        }
    }
    if ((Get-FileHash -LiteralPath $app).Hash -ine $base[2]) {
        throw 'Previous player differs from its pinned SHA-256.'
    }
    Test-InstalledPlayer first $base[0]
    if ($CheckPlayer -and $base[0] -cin '3.2.0','3.2.1','3.2.2' -and $env:RUNNER_ENVIRONMENT -ceq 'github-hosted') {
        $wizardCheck = Join-Path $PSScriptRoot 'check-msi-wizard.ps1'
        & $wizardCheck -Path $msi.FullName -ExpectedState kept -OldVersion $base[0]
        if ((Get-FileHash -LiteralPath $app).Hash -ine $base[2]) { throw 'Inspection changed the previous player.' }
        Remove-Item -LiteralPath $app
        & $wizardCheck -Path $msi.FullName -ExpectedState repair -OldVersion $base[0]
        Invoke-MsiCheck fpus $prior.FullName
        if ((Get-FileHash -LiteralPath $app).Hash -ine $base[2]) { throw 'Failed to recover the previous player.' }
    }
    $phase = 'upgrade'
}
# Never pass shortcut properties during the upgrade or repair. The new MSI must
# read the previous selection before removing the old version.
$restoreLink = if ($desktopOnly) { $desktop } else { $menu }
$linkName = if ($desktopOnly) { 'Desktop' } else { 'Start menu' }
Invoke-MsiCheck i $msi.FullName
try {
    Assert-Installation -StartMenu (!$desktopOnly) -OnDesktop $desktopOnly
    Test-InstalledPlayer $phase $version
    Write-Output "PASS Luma $version per-user installation, player SHA-256, registry and $linkName shortcut only"
    [IO.File]::WriteAllText($neighbor, $token)
    Remove-Item -LiteralPath $app, $restoreLink
    Assert-Absent @($app, $menu, $desktop)
    Invoke-MsiCheck fpus $msi.FullName
    Assert-Installation -StartMenu (!$desktopOnly) -OnDesktop $desktopOnly
    Test-InstalledPlayer restart $version
    if ($CheckIntegration) {
        if (!$CheckPlayer -or $Previous) { throw 'Integration checks require the clean player workflow.' }
        # Use the runtime unpacked by the verified MSI on this clean VM.
        # The probe uses a separate, muted profile and exits before removal.
        $runtime = Join-Path (Split-Path -Parent $PSScriptRoot) ".cache/v05/qa-installer-$token/nosociety-music/runtime"
        $matchesVersion = @(Get-ChildItem -LiteralPath $runtime -Directory -Force | Where-Object Name -Like "$version-*")
        if ($matchesVersion.Count -ne 1) { throw 'Missing or ambiguous installed runtime.' }
        $env:TEST_EXE = Join-Path $matchesVersion[0].FullName 'noctlume.exe'
        if (!(Test-Path -LiteralPath $env:TEST_EXE -PathType Leaf)) { throw 'Installed player is missing.' }
        node ./scripts/check-windows-media-host.mjs
        if ($LASTEXITCODE) { throw 'Windows media integration check failed.' }
    }
    Write-Output "PASS Windows Installer restored the missing executable and $linkName shortcut only"
} finally {
    Invoke-MsiCheck x $product
}
Assert-NoMsiRegistration
Assert-Absent ($untouched + @($app, $menu, $desktop, $key))
if ([IO.File]::ReadAllText($neighbor) -cne $token) { throw 'Uninstall changed the unrelated file.' }
Write-Output 'PASS uninstall removed the product, preserved the unrelated file and left the profile untouched'
if ($CheckPlayer -and !$Previous) {
    Invoke-MsiCheck i $msi.FullName
    try {
        Assert-Installation
        Test-InstalledPlayer restart $version
        Write-Output 'PASS reinstall after uninstall restored the existing home layout'
    } finally {
        Invoke-MsiCheck x $product
    }
    Assert-NoMsiRegistration
    Assert-Absent ($untouched + @($app, $menu, $desktop, $key))
    if ([IO.File]::ReadAllText($neighbor) -cne $token) { throw 'Reinstallation changed the unrelated file.' }
}

# The default (1,0) was tested above. Exercise the other three choices including
# a missing link during repair. Leave the unrelated file in place between runs.
if (!$Previous -and !$CheckPlayer) {
    foreach ($pair in @('01','11','00')) {
        $startMenu = $pair[0] -eq '1'
        $onDesktop = $pair[1] -eq '1'
        $options = 'STARTMENU_SHORTCUT={0} DESKTOP_SHORTCUT={1}' -f $pair[0], $pair[1]
        Invoke-MsiCheck i $msi.FullName $options
        try {
            Assert-Installation $startMenu $onDesktop
            if ($startMenu) { Remove-Item -LiteralPath $menu }
            if ($onDesktop) { Remove-Item -LiteralPath $desktop }
            Invoke-MsiCheck fpus $msi.FullName
            Assert-Installation $startMenu $onDesktop
        } finally {
            Invoke-MsiCheck x $product
        }
        Assert-NoMsiRegistration
        Assert-Absent ($untouched + @($app, $menu, $desktop, $key))
        if ([IO.File]::ReadAllText($neighbor) -cne $token) { throw 'Choice tests changed the unrelated file.' }
        Write-Output "PASS $options, repair and removal"
    }
}
