#Requires -Version 7.0
# This wrapper is for the disposable GitHub runner only. It never ships with the player.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Path, [Parameter(Mandatory)][string]$ExpectedSha256)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or
    $env:RUNNER_OS -cne 'Windows' -or $env:RUNNER_ARCH -cne 'X64' -or
    $env:GITHUB_EVENT_NAME -cne 'workflow_dispatch' -or $env:GITHUB_REPOSITORY -ine 'kyomi-ml/noctlume') {
    throw 'Run this integration check only on a fresh hosted Windows runner.'
}
$test = Join-Path $PSScriptRoot '../../scripts/check-msi.ps1'
if (Get-Process noctlume -ErrorAction Ignore) { throw 'Expected no running player.' }
# An elevated WebView2 host ignores WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS.
# https://learn.microsoft.com/microsoft-edge/webview2/concepts/security
$principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
if (!$principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    & $test -Path $Path -ExpectedSha256 $ExpectedSha256 -CheckPlayer -CheckIntegration
    return
}
$listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
try {
    $listener.Start()
    $port = $listener.LocalEndpoint.Port
} finally { $listener.Stop() }
$key = 'SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments'
$app = 'noctlume.exe'
$flags = '--remote-debugging-port={0} --mute-audio --host-resolver-rules="MAP *.soundcloud.com ~NOTFOUND, MAP *.sndcdn.com ~NOTFOUND"' -f $port
$policy = [Microsoft.Win32.Registry]::LocalMachine.CreateSubKey($key)
$owned = $false
try {
    if ($policy.GetValueNames() -contains $app -or $policy.GetValueNames() -contains '*') {
        throw 'Preconfigured WebView2 test environment.'
    }
    $policy.SetValue($app, $flags, [Microsoft.Win32.RegistryValueKind]::String)
    $owned = $true
    $env:NOCTLUME_HOSTED_TEST_PORT = "$port"
    & $test -Path $Path -ExpectedSha256 $ExpectedSha256 -CheckPlayer -CheckIntegration
} finally {
    $env:NOCTLUME_HOSTED_TEST_PORT = $null
    try {
        if ($owned -and $policy.GetValue($app) -ceq $flags) {
            $policy.DeleteValue($app)
            if ($policy.GetValueNames() -contains $app) { throw 'Test configuration cleanup failed.' }
            Write-Output 'PASS removed the per-player WebView2 setting on the disposable runner'
        }
    } finally { $policy.Dispose() }
}
