#Requires -Version 7.0
# Creates local manifests only. Windows Installer is opened in read-only mode.
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Version,
    [string] $MsiPath,
    [string] $OutputRoot,
    [string] $ExpectedSha256
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (!$IsWindows) { throw 'Windows with Windows Installer is required.' }
if ($Version -cnotmatch '\A(0|[1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,4})\z' -or
    ([version]$Version).Major -gt 255 -or ([version]$Version).Minor -gt 255 -or
    ([version]$Version).Build -gt 65535) { throw 'Expected an MSI version in major.minor.build format.' }

$root = Split-Path -Parent $PSScriptRoot
$package = Get-Content -Raw -LiteralPath (Join-Path $root 'package.json') | ConvertFrom-Json
$wix = ([xml](Get-Content -Raw -LiteralPath (Join-Path $root 'installer/noctlume.wxs'))).Wix.Package
$name = "noctlume-$Version-x64.msi"
if (!$MsiPath) { $MsiPath = Join-Path $root "release/$name" }
if (!$OutputRoot) { $OutputRoot = Join-Path $root 'release/winget' }
$msi = Get-Item -LiteralPath $MsiPath
if ($msi.PSIsContainer -or $msi.Name -cne $name -or $msi.Length -le 0) {
    throw 'Select the original noctlume x64 MSI for the requested version.'
}
$digest = (Get-FileHash -LiteralPath $msi.FullName -Algorithm SHA256).Hash
if ($ExpectedSha256 -and $digest -ine $ExpectedSha256) { throw 'Release SHA-256 mismatch.' }

function Read-NoctlumeInstaller([string] $Path) {
    $installer = New-Object -ComObject WindowsInstaller.Installer
    $database = $null
    $summary = $null
    $view = $null
    try {
        $database = $installer.GetType().InvokeMember('OpenDatabase', 'InvokeMethod', $null, $installer, @($Path, 0))
        $summary = $database.GetType().InvokeMember('SummaryInformation', 'GetProperty', $null, $database, @(0))
        $template = $summary.GetType().InvokeMember('Property', 'GetProperty', $null, $summary, @(7))
        $sql = 'SELECT `Property`, `Value` FROM `Property`'
        $view = $database.GetType().InvokeMember('OpenView', 'InvokeMethod', $null, $database, @($sql))
        [void]$view.GetType().InvokeMember('Execute', 'InvokeMethod', $null, $view, $null)
        $properties = @{}
        while ($record = $view.GetType().InvokeMember('Fetch', 'InvokeMethod', $null, $view, $null)) {
            try {
                $key = $record.GetType().InvokeMember('StringData', 'GetProperty', $null, $record, @(1))
                $properties[$key] = $record.GetType().InvokeMember('StringData', 'GetProperty', $null, $record, @(2))
            } finally {
                [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($record)
            }
        }
        if ($template -cne "x64;$($properties.ProductLanguage)" -or $properties.ContainsKey('ALLUSERS')) {
            throw 'Expected an x64 per-user MSI.'
        }
        return $properties
    } finally {
        foreach ($com in @($view, $summary, $database, $installer)) {
            if ($null -ne $com) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($com) }
        }
    }
}

$metadata = Read-NoctlumeInstaller $msi.FullName
$publisher = $metadata.Manufacturer
$repository = $metadata.ARPURLINFOABOUT
$locale = [Globalization.CultureInfo]::GetCultureInfo([int]$metadata.ProductLanguage).Name
$product = [Guid]::ParseExact($metadata.ProductCode, 'B').ToString('B').ToUpperInvariant()
$upgrade = [Guid]::ParseExact($metadata.UpgradeCode, 'B').ToString('B').ToUpperInvariant()
if ($package.name -cne 'noctlume' -or $publisher -cne 'kyomi-ml' -or
    $repository -cne "https://github.com/$publisher/$($package.name)" -or
    $metadata.ProductName -cne 'noctlume (MSI)' -or $metadata.ProductVersion -cne $Version -or
    $wix.GetAttribute('Manufacturer') -cne $publisher -or $wix.GetAttribute('Scope') -cne 'perUser' -or
    $wix.GetAttribute('Name') -cne $metadata.ProductName -or $locale -cne 'ru-RU' -or
    [Guid]$wix.GetAttribute('UpgradeCode') -ne [Guid]$upgrade -or $product -eq $upgrade) {
    throw 'The MSI does not match the repository, installer family or requested version.'
}
if ((Get-FileHash -LiteralPath $msi.FullName).Hash -cne $digest) { throw 'The MSI changed during inspection.' }

$id = "$publisher.$($package.name)"
$url = "$repository/releases/download/v$Version/$name"
$schema = '1.10.0'
$header = "PackageIdentifier: $id`nPackageVersion: '$Version'"
$manifests = [ordered]@{}
$manifests["$id.yaml"] = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.version.$schema.schema.json

$header
DefaultLocale: $locale
ManifestType: version
ManifestVersion: $schema
"@
$manifests["$id.locale.$locale.yaml"] = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.defaultLocale.$schema.schema.json

$header
PackageLocale: $locale
Publisher: $publisher
PublisherUrl: https://github.com/$publisher
PublisherSupportUrl: $repository/issues
PrivacyUrl: $repository/blob/v$Version/docs/PRIVACY.md
PackageName: $($package.name)
PackageUrl: $repository
License: $(ConvertTo-Json -Compress -InputObject $package.license)
LicenseUrl: $repository/blob/v$Version/LICENSE
ShortDescription: $(ConvertTo-Json -Compress -InputObject $package.description)
ReleaseNotesUrl: $repository/releases/tag/v$Version
Tags:
- audio
- music
- player
ManifestType: defaultLocale
ManifestVersion: $schema
"@
$manifests["$id.installer.yaml"] = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.installer.$schema.schema.json

$header
InstallerType: wix
InstallerLocale: $locale
Scope: user
UpgradeBehavior: install
InstallModes:
- interactive
- silent
- silentWithProgress
Dependencies:
  ExternalDependencies:
  - Microsoft Edge WebView2 Runtime
Installers:
- Architecture: x64
  InstallerUrl: $url
  InstallerSha256: $digest
  ProductCode: '$product'
  AppsAndFeaturesEntries:
  - DisplayName: '$($metadata.ProductName)'
    DisplayVersion: '$Version'
    Publisher: $publisher
    ProductCode: '$product'
    UpgradeCode: '$upgrade'
ManifestType: installer
ManifestVersion: $schema
"@

$base = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputRoot)
$parent = Join-Path $base "manifests/k/$publisher/$($package.name)"
$target = Join-Path $parent $Version
$utf8 = [Text.UTF8Encoding]::new($false)
foreach ($key in @($manifests.Keys)) {
    $manifests[$key] = ($manifests[$key] -replace '\r?\n', "`r`n") + "`r`n"
}
if (Test-Path -LiteralPath $target) {
    $existing = @(Get-ChildItem -LiteralPath $target -Force)
    if ($existing.Count -ne $manifests.Count) { throw 'Unexpected output files. Select an empty output root.' }
    foreach ($key in $manifests.Keys) {
        if ([IO.File]::ReadAllText((Join-Path $target $key), $utf8) -cne $manifests[$key]) {
            throw 'The existing manifest differs. Select a fresh output root.'
        }
    }
} else {
    # Publish the entire set together, keeping existing releases untouched.
    [void][IO.Directory]::CreateDirectory($parent)
    $parent = (Resolve-Path -LiteralPath $parent).Path
    $target = Join-Path $parent $Version
    $stageName = '.winget-' + [Guid]::NewGuid().ToString('N')
    $stage = Join-Path $parent $stageName
    [void](New-Item -ItemType Directory -Path $stage)
    $folder = Get-Item -LiteralPath $stage
    if ($folder.FullName -ne $stage -or $folder.Attributes -band [IO.FileAttributes]::ReparsePoint -or
        [IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($target)) -ne $parent) {
        throw 'Unexpected staging path.'
    }
    foreach ($key in $manifests.Keys) {
        [IO.File]::WriteAllText((Join-Path $stage $key), $manifests[$key], $utf8)
    }
    [IO.Directory]::Move($stage, $target)
}
[PSCustomObject]@{
    Identifier = $id
    Version = $Version
    ManifestDirectory = $target
    InstallerUrl = $url
    InstallerSha256 = $digest
    ProductCode = $product
    UpgradeCode = $upgrade
}
