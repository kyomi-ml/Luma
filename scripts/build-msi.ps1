# Windows x64, PowerShell 7 and a .NET runtime. No global installation of WiX.
[CmdletBinding()]
param([string] $ExpectedSha256)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = (Get-Content -Raw -LiteralPath (Join-Path $root 'package.json') | ConvertFrom-Json).version
if ($version -notmatch '^(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,4})$' -or
    [version]$version -gt [version]'255.255.65535' -or [version]::Parse($version).Minor -gt 255 -or
    [version]::Parse($version).Build -gt 65535) { throw 'Invalid MSI ProductVersion' }
$release = Join-Path $root 'release'
$portable = Join-Path $release "noctlume-$version-Portable.exe"
$sha = (Get-FileHash -LiteralPath $portable -Algorithm SHA256).Hash
if ($ExpectedSha256 -and $sha -ne $ExpectedSha256) { throw 'Portable SHA-256 mismatch.' }
$info = [Diagnostics.FileVersionInfo]::GetVersionInfo($portable)
if ($info.ProductName -cne 'Luma' -or $info.FileDescription -cne 'Luma' -or $info.FileVersion -ne $version) {
    throw 'Portable branding or version mismatch.'
}
$cache = Join-Path $root '.cache'
$workName = 'msi-' + [Guid]::NewGuid().ToString('N')
$work = Join-Path $cache $workName
New-Item -ItemType Directory -Path $work -Force | Out-Null

function Expand-WixPackage([string]$Id, [string]$Digest) {
    $package = "$Id.5.0.2.nupkg"
    $archive = Join-Path $cache $package
    if (!(Test-Path -LiteralPath $archive)) {
        $download = Join-Path $work $package
        Invoke-WebRequest "https://api.nuget.org/v3-flatcontainer/$Id/5.0.2/$package" -OutFile $download -TimeoutSec 90 -MaximumRetryCount 2
        if ((Get-FileHash -LiteralPath $download).Hash -ne $Digest) { throw "Unverified download: $package" }
        [IO.File]::Move($download, $archive)
    }
    if ((Get-FileHash -LiteralPath $archive).Hash -ne $Digest) { throw "Unexpected cached file: $package" }
    [IO.Compression.ZipFile]::ExtractToDirectory($archive, (Join-Path $work $Id))
}

try {
    Expand-WixPackage 'wix' 'F30EF0C74E2A986126539C5780BE93AC24E8136EAF723B1937B26272703AE173'
    Expand-WixPackage 'wixtoolset.ui.wixext' '5EF2C707614B9F70B6BBADD2D4ABCB4124EFEE215E9B16BFBC80113079A604C7'
    & (Join-Path $root 'installer/art.ps1') -Work $work -IconPath (Join-Path $root 'public/icon.png')
    $inspection = Join-Path $root 'installer/outcome.rs'
    rustc --edition 2024 -D warnings --test $inspection -o (Join-Path $work 'outcome-tests.exe')
    if ($LASTEXITCODE) { throw 'Cannot build installer verification tests.' }
    & (Join-Path $work 'outcome-tests.exe')
    if ($LASTEXITCODE) { throw 'Installer state verification failed.' }
    rustc --edition 2024 -D warnings --target x86_64-pc-windows-msvc --crate-type cdylib --remap-path-prefix "$root=/source" --remap-path-prefix "$env:USERPROFILE=/user" -C link-arg=/NOIMPLIB -C target-feature=+crt-static -C opt-level=s -C strip=symbols $inspection -o (Join-Path $work 'outcome.dll')
    if ($LASTEXITCODE) { throw 'Cannot build the read-only installation check.' }
    $license = [IO.File]::ReadAllText((Join-Path $root 'LICENSE')).Replace('\','\\').Replace('{','\{').Replace('}','\}')
    $rtf = '{\rtf1\ansi\deff0{\fonttbl{\f0 Segoe UI;}}\f0\fs18 ' + ($license -replace '\r?\n','\line ') + '}'
    [IO.File]::WriteAllText((Join-Path $work 'license.rtf'), $rtf, [Text.Encoding]::ASCII)

    # Rebuilding one version keeps its ProductCode. Major upgrades share the UpgradeCode in the .wxs.
    $key = [Text.Encoding]::UTF8.GetBytes("kyomi-ml/noctlume/windows-x64/msi/$version")
    $id = [Security.Cryptography.SHA256]::HashData($key)[0..15]
    $id[7] = ($id[7] -band 15) -bor 128
    $id[8] = ($id[8] -band 63) -bor 128
    $product = [Guid]::new([byte[]]$id).ToString('D').ToUpperInvariant()
    $name = "Luma-$version-x64.msi"
    $msi = Join-Path $work $name
    $wix = Join-Path $work 'wix/tools/net6.0/any/wix.dll'
    $ui = Join-Path $work 'wixtoolset.ui.wixext/wixext5/WixToolset.UI.wixext.dll'
    $payloadMiB = [Math]::Ceiling((Get-Item -LiteralPath $portable).Length / 1MB)
    $arguments = @(
        'build', (Join-Path $root 'installer/noctlume.wxs'), (Join-Path $root 'installer/shortcuts.wxs'), '-arch', 'x64',
        '-ext', $ui, '-culture', 'ru-RU', '-pdbtype', 'none',
        '-d', "Version=$version", '-d', "ProductCode=$product", '-d', "Work=$work",
        '-d', "Root=$root", '-d', "Portable=$portable", '-d', "PayloadSha256=$sha",
        '-d', "PayloadMiB=$payloadMiB", '-out', $msi
    )
    dotnet $wix @arguments
    if ($LASTEXITCODE) { throw 'MSI build failed.' }
    & (Join-Path $PSScriptRoot 'check-msi-layout.ps1') -Path $msi
    if ((Get-FileHash -LiteralPath $portable).Hash -ne $sha) { throw 'Portable changed during build.' }
    # Check the final cabinet contents without launching Windows Installer.
    $extract = Join-Path $work 'inspection'
    dotnet $wix msi decompile $msi -x $extract -o (Join-Path $work 'inspection.wxs')
    if ($LASTEXITCODE) { throw 'Cannot inspect the generated MSI.' }
    $inspector = Join-Path $extract 'Binary/NoctlumeInspector'
    if ((Get-FileHash -LiteralPath $inspector -Algorithm SHA256).Hash -cne
        (Get-FileHash -LiteralPath (Join-Path $work 'outcome.dll') -Algorithm SHA256).Hash) {
        throw 'Unexpected installer status helper in the MSI.'
    }
    $embedded = @(Get-ChildItem -LiteralPath (Join-Path $extract 'File') -File -Recurse)
    if ($embedded.Count -ne 1 -or $embedded[0].Name -cne 'PlayerExe' -or
        (Get-FileHash -LiteralPath $embedded[0].FullName -Algorithm SHA256).Hash -cne $sha) {
        throw 'Unexpected files or executable hash in the MSI cabinet.'
    }
    $target = Join-Path $release $name
    [IO.File]::Move($msi, $target, $true)
    Write-Output "MSI $version ProductCode {$product}, Portable SHA-256 $sha"
    Get-FileHash -LiteralPath $target -Algorithm SHA256
} finally {
    $resolved = (Resolve-Path -LiteralPath $work).Path
    if ($resolved -ne (Join-Path (Resolve-Path -LiteralPath $cache).Path $workName) -or
        ((Get-Item -LiteralPath $resolved).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Unexpected build path. Cleanup skipped.'
    }
    Remove-Item -LiteralPath $resolved -Recurse -Force
}
