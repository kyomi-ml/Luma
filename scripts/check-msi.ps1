[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Path,
    [Parameter(Mandatory)] [string] $Portable,
    [switch] $CheckPlayer,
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
$source = Get-Item -LiteralPath $Portable
if ($msi.Name -cnotmatch '^noctlume-(\d+\.\d+\.\d+)-x64\.msi$' -or
    $msi.PSIsContainer -or $source.PSIsContainer -or $source.Extension -ine '.exe' -or
    $msi.Length -le 0 -or $source.Length -le 0) {
    throw 'Expected a noctlume x64 MSI and a Portable executable.'
}
$version = $Matches[1]
$expected = (Get-FileHash -LiteralPath $source.FullName -Algorithm SHA256).Hash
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
if ($properties.ProductName -cne 'noctlume (MSI)' -or $properties.ProductVersion -cne $version -or
    $properties.Manufacturer -cne 'kyomi-ml' -or $properties.UpgradeCode -ine '{1104BF22-FD48-461F-9369-9BD1D4B2887C}') {
    throw 'The MSI product or version does not match the release.'
}
$product = [Guid]::ParseExact($properties.ProductCode, 'B').ToString('B').ToUpperInvariant()
$upgrade = [Guid]::ParseExact($properties.UpgradeCode, 'B').ToString('B').ToUpperInvariant()
$folder = Join-Path $env:LOCALAPPDATA 'Programs\noctlume MSI'
$app = Join-Path $folder 'noctlume.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'noctlume (MSI).lnk'
$key = 'HKCU:\Software\kyomi-ml\noctlume\MSI'
$untouched = @(
    (Join-Path $env:LOCALAPPDATA 'nosociety-music')
    (Join-Path $env:LOCALAPPDATA 'Programs\noctlume')
    (Join-Path ([Environment]::GetFolderPath('Programs')) 'noctlume.lnk')
    (Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'noctlume (MSI).lnk')
    'HKLM:\Software\kyomi-ml\noctlume'
)

function Assert-NoMsiRegistration {
    $state = $installer.GetType().InvokeMember('ProductState', 'GetProperty', $null, $installer, @($product))
    $related = $installer.GetType().InvokeMember('RelatedProducts', 'GetProperty', $null, $installer, @($upgrade))
    if ($state -ne -1 -or @($related).Count -ne 0) {
        throw 'Found an installed or advertised noctlume product.'
    }
}

function Assert-Absent([string[]] $Paths) {
    foreach ($item in $Paths) {
        if (Test-Path -LiteralPath $item) { throw 'Unexpected noctlume files or registry keys detected.' }
    }
}

function Invoke-MsiCheck([string] $Operation, [string] $Target) {
    $log = Join-Path $env:RUNNER_TEMP ("noctlume-" + [Guid]::NewGuid().ToString('N') + '.log')
    try {
        $arguments = '/{0} "{1}" /qn /norestart /Lwe "{2}"' -f $Operation, $Target, $log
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

function Assert-Installation {
    Assert-Absent $untouched
    $assignment = $installer.GetType().InvokeMember('ProductInfo', 'GetProperty', $null, $installer, @($product, 'AssignmentType'))
    if ($assignment -cne '0') { throw 'Expected a per-user installation.' }
    foreach ($item in @($folder, $app, $shortcut)) {
        if ((Get-Item -LiteralPath $item).Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw 'Unexpected reparse point in the MSI installation.'
        }
    }
    if ((Get-FileHash -LiteralPath $app -Algorithm SHA256).Hash -cne $expected) {
        throw 'The installed executable differs from Portable.'
    }
    $installedVersion = Get-ItemPropertyValue -LiteralPath $key -Name Version
    if ($installedVersion -isnot [string] -or $installedVersion -cne $version) {
        throw 'The per-user version marker differs from the release.'
    }
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($shortcut)
    if ($link.TargetPath -ine $app -or $link.Arguments) { throw 'Incorrect Start menu shortcut target.' }
}

Assert-Absent ($untouched + @($folder, $shortcut, 'HKCU:\Software\kyomi-ml\noctlume'))
Assert-NoMsiRegistration
$token = [Guid]::NewGuid().ToString('N')
$neighbor = Join-Path $folder "unrelated-$token.txt"

function Test-InstalledPlayer([string] $Phase, [string] $PlayerVersion) {
    if (!$CheckPlayer) { return }
    pwsh -NoProfile -File (Join-Path $PSScriptRoot 'check-installed-ui.ps1') -Exe $app -Version $PlayerVersion -Profile "installer-$token" -Phase $Phase
    if ($LASTEXITCODE) { throw "Installed player test failed on $Phase." }
}

$phase = 'first'
if ($Previous) {
    $prior = Get-Item -LiteralPath $Previous
    $known = @{
        'noctlume-2.1.0-x64.msi' = @('2.1.0', 'b548add1ac1ed6cfd017abc00dd1bc21b2014c10986313bee4876105889c5dfb', 'fd6a340c7f6d325026ea731910217dbe02eeed4983e2dc7f64dd2f3bd02309ef')
        'noctlume-2.1.1-x64.msi' = @('2.1.1', '82467eca48a8d07d26ddf26bd78dbf107decf88d472c4c411a81dbb19d085593', 'a1f4e8661059a47644e0dfc27ab6a27ead7aa0ca8518a602b64ff4b4dddc6221')
    }
    $base = $known[$prior.Name]
    if (!$base -or [version]$version -le [version]$base[0] -or (Get-FileHash -LiteralPath $prior.FullName).Hash -ine $base[1]) {
        throw 'Expected an upgrade from a known older MSI.'
    }
    Invoke-MsiCheck i $prior.FullName
    if ((Get-FileHash -LiteralPath $app).Hash -ine $base[2]) {
        throw 'Previous player differs from its original Portable.'
    }
    Test-InstalledPlayer first $base[0]
    $phase = 'upgrade'
}
Invoke-MsiCheck i $msi.FullName
try {
    Assert-Installation
    Test-InstalledPlayer $phase $version
    Write-Output "PASS noctlume $version per-user installation, Portable SHA-256, registry and Start menu"
    [IO.File]::WriteAllText($neighbor, $token)
    Remove-Item -LiteralPath $app
    Assert-Absent @($app)
    Invoke-MsiCheck fp $msi.FullName
    Assert-Installation
    Test-InstalledPlayer restart $version
    Write-Output 'PASS Windows Installer restored the missing executable byte for byte'
} finally {
    Invoke-MsiCheck x $product
}
Assert-NoMsiRegistration
Assert-Absent ($untouched + @($app, $shortcut, $key))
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
    Assert-Absent ($untouched + @($app, $shortcut, $key))
    if ([IO.File]::ReadAllText($neighbor) -cne $token) { throw 'Reinstallation changed the unrelated file.' }
}
