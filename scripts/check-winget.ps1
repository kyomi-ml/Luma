#Requires -Version 7.0
# No installation, repository submission, source updates or changes to WinGet settings.
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Version,
    [string] $MsiPath,
    [string] $ExpectedSha256
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path -Parent $PSScriptRoot
$generator = Join-Path $PSScriptRoot 'build-winget.ps1'
if (!$MsiPath) { $MsiPath = Join-Path $root "release/Luma-$Version-x64.msi" }
$msi = Get-Item -LiteralPath $MsiPath
$hash = (Get-FileHash -LiteralPath $msi.FullName -Algorithm SHA256).Hash
if ($ExpectedSha256 -and $hash -ine $ExpectedSha256) { throw 'MSI differs from the release digest.' }
$out = Join-Path $root ('.cache/winget-test-' + [Guid]::NewGuid().ToString('N'))
$argsForBuild = @{ Version = $Version; MsiPath = $msi.FullName; OutputRoot = $out; ExpectedSha256 = $hash }

function Assert-ManifestRejected([hashtable] $Parameters) {
    try { & $generator @Parameters | Out-Null }
    catch { return }
    throw 'The generator accepted invalid input.'
}

foreach ($invalid in @('1.2', '../2.1.1', '1.999.0', '01.2.3', '0.1.65536')) {
    $change = $argsForBuild.Clone()
    $change.Version = $invalid
    Assert-ManifestRejected $change
}
$change = $argsForBuild.Clone()
$change.ExpectedSha256 = '0' * 64
Assert-ManifestRejected $change
$change = $argsForBuild.Clone()
$change.Version = if ($Version -eq '1.0.0') { '1.0.1' } else { '1.0.0' }
Assert-ManifestRejected $change
if (Test-Path -LiteralPath $out) { throw 'A rejected build generated output.' }

$result = & $generator @argsForBuild
$dir = $result.ManifestDirectory
$id = 'kyomi-ml.noctlume'
$names = @("$id.yaml", "$id.locale.ru-RU.yaml", "$id.installer.yaml")
$files = @(Get-ChildItem -LiteralPath $dir -Force)
if ($files.Count -ne 3 -or (Compare-Object $names $files.Name -CaseSensitive)) {
    throw 'Expected exactly the version, installer and default locale manifests.'
}
$locale = Get-Content -LiteralPath (Join-Path $dir "$id.locale.ru-RU.yaml") -Raw
if (!$locale.Contains('PackageName: Luma') -or !$locale.Contains('PackageUrl: https://github.com/kyomi-ml/Luma')) {
    throw 'Wrong WinGet display name or repository.'
}
$installer = Get-Content -LiteralPath (Join-Path $dir "$id.installer.yaml") -Raw
foreach ($value in @(
    "https://github.com/kyomi-ml/Luma/releases/download/v$Version/Luma-$Version-x64.msi",
    $hash, $result.ProductCode, '{1104BF22-FD48-461F-9369-9BD1D4B2887C}',
    'Scope: user', 'Architecture: x64', "DisplayName: 'Luma'"
)) {
    if (!$installer.Contains($value)) { throw "Missing or unexpected manifest value: $value" }
}
$hashes = foreach ($file in $files) { (Get-FileHash -LiteralPath $file.FullName).Hash }
$again = & $generator @argsForBuild
if ($again.ManifestDirectory -cne $dir) { throw 'Output is not deterministic.' }
$after = foreach ($file in $files) { (Get-FileHash -LiteralPath $file.FullName).Hash }
if (Compare-Object $hashes $after) { throw 'Manifest changed on a repeated build.' }
# Refuse a pre-existing, incomplete package without overwriting user work.
$change = $argsForBuild.Clone()
$change.OutputRoot = Join-Path $out 'busy'
$busy = Join-Path $change.OutputRoot "manifests/k/kyomi-ml/noctlume/$Version"
[void][IO.Directory]::CreateDirectory($busy)
$sentinel = Join-Path $busy "$id.yaml"
[IO.File]::WriteAllText($sentinel, 'untouched')
Assert-ManifestRejected $change
if ([IO.File]::ReadAllText($sentinel) -cne 'untouched') { throw 'The existing manifest changed.' }
& winget.exe validate --manifest $dir --disable-interactivity
if ($LASTEXITCODE) { throw 'WinGet rejected the manifest.' }
Write-Output "PASS $id $Version, three files, MSI metadata, digest, repeatability and rejected inputs."
