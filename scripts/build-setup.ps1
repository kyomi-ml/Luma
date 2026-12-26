[CmdletBinding()]
param([switch] $Test)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = (Get-Content -Raw -LiteralPath (Join-Path $root 'package.json') | ConvertFrom-Json).version
if ($version -notmatch '^(0|[1-9][0-9]{0,4})\.(0|[1-9][0-9]{0,4})\.(0|[1-9][0-9]{0,4})$' -or
    (($version.Split('.') | ForEach-Object { [int]$_ } | Measure-Object -Maximum).Maximum -gt 65534)) {
    throw 'Expected a numeric major.minor.patch version in package.json.'
}
$compiler = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
if (!(Test-Path -LiteralPath $compiler -PathType Leaf)) { throw 'Windows x64 with .NET Framework 4.8 is required.' }
$release = Join-Path $root 'release'
$file = "noctlume-$version-Setup.exe"
$portable = Join-Path $release "noctlume-$version-Portable.exe"
$cache = Join-Path $root '.cache'
$workName = 'setup-' + [Guid]::NewGuid().ToString('N')
$work = Join-Path $cache $workName
New-Item -ItemType Directory -Path $work | Out-Null
try {
    if ($Test) {
        $portable = Join-Path $work 'fixture.bin'
        [IO.File]::WriteAllBytes($portable, [Text.Encoding]::ASCII.GetBytes('noctlume fixture for Setup tests'))
    }
    $source = Get-Item -LiteralPath $portable
    if ($source.Length -le 0) { throw 'Empty Portable file.' }
    $digest = (Get-FileHash -LiteralPath $portable -Algorithm SHA256).Hash
    $generated = Join-Path $work 'Pin.cs'
    @"
using System.Reflection;
[assembly: AssemblyTitle("noctlume Setup")]
[assembly: AssemblyProduct("noctlume")]
[assembly: AssemblyCompany("kyomi-ml")]
[assembly: AssemblyCopyright("Copyright 2026 kyomi-ml, GPL-3.0-only")]
[assembly: AssemblyVersion("$version.0")]
[assembly: AssemblyFileVersion("$version.0")]
[assembly: AssemblyInformationalVersion("$version")]
namespace NoctlumeSetup {
    internal static class Pin {
        internal const string Version = "$version";
        internal const string Sha256 = "$digest";
        internal const long Length = $($source.Length)L;
    }
}
"@ | Set-Content -LiteralPath $generated -Encoding utf8
    $exe = Join-Path $work $file
    $flags = @(
        '/nologo', '/platform:x64', '/optimize+', '/warnaserror+', '/codepage:65001',
        '/reference:System.Windows.Forms.dll', '/reference:System.Drawing.dll', '/reference:Microsoft.CSharp.dll',
        "/win32icon:$root\public\icon.ico", "/win32manifest:$root\installer\app.manifest",
        "/resource:$root\LICENSE,noctlume.LICENSE",
        $generated, "$root\installer\Installation.cs", "$root\installer\SetupWindow.cs"
    )
    & $compiler '/target:winexe' "/out:$exe" @flags
    if ($LASTEXITCODE) { throw 'Setup compiler failed.' }
    $meta = [Diagnostics.FileVersionInfo]::GetVersionInfo($exe)
    if ($meta.FileVersion -ne "$version.0" -or $meta.ProductName -ne 'noctlume') {
        throw 'Setup metadata mismatch.'
    }
    if ($Test) {
        $runner = Join-Path $work 'checks.exe'
        & $compiler '/target:exe' '/main:NoctlumeSetup.Checks' "/out:$runner" @flags "$root\installer\Checks.cs"
        if ($LASTEXITCODE) { throw 'Setup test compiler failed.' }
        & $runner $work
        if ($LASTEXITCODE) { throw 'Setup checks failed.' }
        Write-Output "PASS setup $version metadata, $((Get-Item -LiteralPath $exe).Length) bytes (fixture only)"
    } else {
        if ((Get-FileHash -LiteralPath $portable -Algorithm SHA256).Hash -ne $digest) {
            throw 'Portable changed during the build. Rebuild Setup for the final Portable.'
        }
        $target = Join-Path $release $file
        if (Test-Path -LiteralPath $target) {
            [IO.File]::Replace($exe, $target, (Join-Path $work 'previous-Setup.exe'))
        } else {
            [IO.File]::Move($exe, $target)
        }
        Write-Output "Pinned Portable $version SHA256 $digest"
        Get-FileHash -LiteralPath $target -Algorithm SHA256
    }
} finally {
    $resolved = (Resolve-Path -LiteralPath $work).Path
    if ($resolved -ne (Join-Path (Resolve-Path -LiteralPath $cache).Path $workName) -or
        ((Get-Item -LiteralPath $resolved).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Unexpected temporary directory. Cleanup skipped.'
    }
    Remove-Item -LiteralPath $resolved -Recurse -Force
}
