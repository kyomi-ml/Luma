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
npm.cmd run package:portable
exit $LASTEXITCODE
