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
if ([Diagnostics.FileVersionInfo]::GetVersionInfo($portable).FileVersion -ne $version) {
    throw 'Portable version mismatch.'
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

function New-InstallerArt([string]$Name, [int]$Height) {
    $bitmap = [Drawing.Bitmap]::new(493, $Height, [Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $canvas = [Drawing.Graphics]::FromImage($bitmap)
    $logo = [Drawing.Image]::FromFile((Join-Path $root 'public/icon.png'))
    try {
        $canvas.Clear([Drawing.Color]::White)
        $canvas.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        if ($Height -eq 58) {
            $canvas.DrawImage($logo, 439, 6, 46, 46)
        } else {
            $panel = [Drawing.Rectangle]::new(0,0,158,$Height)
            $brush = [Drawing.Drawing2D.LinearGradientBrush]::new($panel,
                [Drawing.Color]::FromArgb(52,52,52), [Drawing.Color]::FromArgb(5,5,5), 65.0)
            $font = [Drawing.Font]::new('Segoe UI', 18, [Drawing.FontStyle]::Bold, [Drawing.GraphicsUnit]::Pixel)
            $center = [Drawing.StringFormat]::new()
            try {
                $center.Alignment = [Drawing.StringAlignment]::Center
                $canvas.FillRectangle($brush, $panel)
                $canvas.DrawImage($logo, 36, 90, 86, 86)
                $canvas.TextRenderingHint = [Drawing.Text.TextRenderingHint]::AntiAliasGridFit
                $canvas.DrawString('noctlume', $font, [Drawing.Brushes]::White, [Drawing.PointF]::new(79,180), $center)
            } finally { $font.Dispose(); $brush.Dispose(); $center.Dispose() }
        }
        $bitmap.Save((Join-Path $work $Name), [Drawing.Imaging.ImageFormat]::Bmp)
    } finally { $canvas.Dispose(); $bitmap.Dispose(); $logo.Dispose() }
}

try {
    Expand-WixPackage 'wix' 'F30EF0C74E2A986126539C5780BE93AC24E8136EAF723B1937B26272703AE173'
    Expand-WixPackage 'wixtoolset.ui.wixext' '5EF2C707614B9F70B6BBADD2D4ABCB4124EFEE215E9B16BFBC80113079A604C7'
    Add-Type -AssemblyName System.Drawing
    New-InstallerArt 'banner.bmp' 58
    New-InstallerArt 'dialog.bmp' 312
    $license = [IO.File]::ReadAllText((Join-Path $root 'LICENSE')).Replace('\','\\').Replace('{','\{').Replace('}','\}')
    $rtf = '{\rtf1\ansi\deff0{\fonttbl{\f0 Segoe UI;}}\f0\fs18 ' + ($license -replace '\r?\n','\line ') + '}'
    [IO.File]::WriteAllText((Join-Path $work 'license.rtf'), $rtf, [Text.Encoding]::ASCII)

    # Rebuilding one version keeps its ProductCode. Major upgrades share the UpgradeCode in the .wxs.
    $key = [Text.Encoding]::UTF8.GetBytes("kyomi-ml/noctlume/windows-x64/msi/$version")
    $id = [Security.Cryptography.SHA256]::HashData($key)[0..15]
    $id[7] = ($id[7] -band 15) -bor 128
    $id[8] = ($id[8] -band 63) -bor 128
    $product = [Guid]::new([byte[]]$id).ToString('D').ToUpperInvariant()
    $name = "noctlume-$version-x64.msi"
    $msi = Join-Path $work $name
    $wix = Join-Path $work 'wix/tools/net6.0/any/wix.dll'
    $ui = Join-Path $work 'wixtoolset.ui.wixext/wixext5/WixToolset.UI.wixext.dll'
    $arguments = @(
        'build', (Join-Path $root 'installer/noctlume.wxs'), (Join-Path $root 'installer/shortcuts.wxs'), '-arch', 'x64',
        '-ext', $ui, '-culture', 'ru-RU', '-pdbtype', 'none',
        '-d', "Version=$version", '-d', "ProductCode=$product", '-d', "Work=$work",
        '-d', "Root=$root", '-d', "Portable=$portable", '-d', "PayloadSha256=$sha", '-out', $msi
    )
    dotnet $wix @arguments
    if ($LASTEXITCODE) { throw 'MSI build failed.' }
    if ((Get-FileHash -LiteralPath $portable).Hash -ne $sha) { throw 'Portable changed during build.' }
    # Check the final cabinet contents without launching Windows Installer.
    $extract = Join-Path $work 'inspection'
    dotnet $wix msi decompile $msi -x $extract -o (Join-Path $work 'inspection.wxs')
    if ($LASTEXITCODE) { throw 'Cannot inspect the generated MSI.' }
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
