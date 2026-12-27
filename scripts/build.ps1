$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
$env:npm_config_cache = Join-Path $PWD '.cache/npm'
$env:CARGO_HOME = Join-Path $PWD '.cache/cargo'
$env:CARGO_TARGET_DIR = Join-Path $PWD '.cache/target'
$env:TEMP = Join-Path $PWD '.cache/tmp'
$env:TMP = $env:TEMP
New-Item -ItemType Directory -Force -Path $env:TEMP | Out-Null
if (!(Test-Path -LiteralPath 'node_modules/.bin/vite.cmd')) {
    npm.cmd ci --ignore-scripts
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
}
npm.cmd test
if ($LASTEXITCODE) { exit $LASTEXITCODE }
# The EXE is an intermediate file for WiX. Only distribute the MSI.
$env:NOCTLUME_VARIANT = 'light'
npm.cmd run package:payload
if ($LASTEXITCODE) { exit $LASTEXITCODE }
python -B ./scripts/verify-release.py --variant light
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$version = (Get-Content -Raw -LiteralPath 'package.json' | ConvertFrom-Json).version
$payload = Get-FileHash -LiteralPath "release/noctlume-$version-Portable.exe" -Algorithm SHA256
pwsh -NoProfile -File ./scripts/build-msi.ps1 -ExpectedSha256 $payload.Hash
exit $LASTEXITCODE
