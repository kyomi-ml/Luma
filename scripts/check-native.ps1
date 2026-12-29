#Requires -Version 7.0
<#
.SYNOPSIS
Test the locked Rust crates and run the silent window driver on an isolated desktop.
Build the compatibility web assets with npm run build before invoking this script.
#>
[CmdletBinding()]
param([switch]$Upgrade, [switch]$Offline, [string]$TargetDirectory)

$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Luma desktop checks require Windows.' }
$project = Split-Path -Parent $PSScriptRoot
$settings = @('CARGO_TARGET_DIR','CARGO_PROFILE_DEV_DEBUG','CARGO_PROFILE_TEST_DEBUG','CARGO_INCREMENTAL')
$before = @{}
foreach ($key in $settings) { $before[$key] = [Environment]::GetEnvironmentVariable($key,'Process') }

function Invoke-LumaCargo {
    param([string]$Operation,[string]$Project,[string[]]$Extra = @())
    $arguments = @($Operation,'--locked','--manifest-path',"$Project/Cargo.toml")
    if ($Offline) { $arguments += '--offline' }
    Write-Output "Running $Operation for $Project"
    & cargo @arguments @Extra
    if ($LASTEXITCODE) { throw "Cargo $Operation failed in $Project" }
}

Push-Location $project
try {
    if (!(Test-Path -LiteralPath 'dist/background.html')) { throw 'Run npm run build before the native checks.' }
    $env:CARGO_TARGET_DIR = if ($TargetDirectory) { [IO.Path]::GetFullPath($TargetDirectory,$PWD.Path) } else { Join-Path $PWD '.cache/verify' }
    $env:CARGO_PROFILE_DEV_DEBUG = '0'
    $env:CARGO_PROFILE_TEST_DEBUG = '0'
    $env:CARGO_INCREMENTAL = '0'
    foreach ($crate in (Get-ChildItem -LiteralPath crates -Directory -Filter 'luma-*' | Sort-Object Name)) {
        Invoke-LumaCargo 'test' "crates/$($crate.Name)"
    }
    Invoke-LumaCargo 'test' 'native'
    Invoke-LumaCargo 'test' 'src-tauri' @('--','--test-threads=1')
    Invoke-LumaCargo 'build' 'src-tauri' @('--features','qa')
    $options = @()
    if ($Upgrade) { $options += '--upgrade' }
    python -B scripts/check-native-player.py "$env:CARGO_TARGET_DIR\debug\noctlume.exe" @options
    if ($LASTEXITCODE) { throw 'Native player verification failed' }
    & ./scripts/check-native-media.ps1 -Fixture
} finally {
    foreach ($key in $settings) { [Environment]::SetEnvironmentVariable($key,$before[$key],'Process') }
    Pop-Location
}
