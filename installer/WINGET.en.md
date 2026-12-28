# Luma with a local WinGet manifest

For **3.3.1**, [install the MSI](../README.en.md) or generate a local manifest from the verified MSI as shown below. The [archived manifest set](https://github.com/kyomi-ml/Luma/releases/download/v3.0.0/noctlume-3.0.0-winget.zip) and its [checksum](https://github.com/kyomi-ml/Luma/releases/download/v3.0.0/SHA256SUMS.txt) apply only to version 3.0.0.

[Русский](WINGET.md) · [Installers and repair in Russian](README.md) · [GitHub releases](https://github.com/kyomi-ml/Luma/releases)

The MSI targets Windows x64 and installs for the current user. The local package ID is `kyomi-ml.noctlume`. Generating a manifest does not submit a package to the Microsoft community repository.

In Luma 3.2.2, 3.2.3 or 3.3.0, use **Settings → Storage → Check for updates**. For a first installation or an upgrade from noctlume, download `Luma-3.3.1-x64.msi` and run it under the same Windows account. Older versions of noctlume cannot install this release automatically because the repository name changed. The player requires Microsoft Edge WebView2 Runtime. WinGet validation does not check this external dependency. Before updating, make a profile backup and exit the player, including the tray instance.

## Validate a prepared set

Keep all three YAML files for one version together in a separate directory. They describe the version, installer and default Russian package metadata. In PowerShell, point to the directory containing the files.

```powershell
$Manifest = (Resolve-Path -LiteralPath './manifest').Path
winget validate --manifest $Manifest --disable-interactivity
if ($LASTEXITCODE) { throw 'Manifest validation failed.' }
```

[WinGet validation](https://learn.microsoft.com/en-us/windows/package-manager/winget/validate) checks the manifest structure. Compare `InstallerUrl` to the MSI link on the official release page and `InstallerSha256` to the MSI entry in that release's `SHA256SUMS.txt`. The MSI has no publisher signature. A matching checksum confirms that the file matches the release.

## Generate a set from an MSI

Use PowerShell 7, an existing WinGet installation and the source tree containing the [generator](../scripts/build-winget.ps1). Place the downloaded MSI in the repository's `release` directory and keep its original name. Open PowerShell in the repository root. This example uses the 3.3.1 MSI. Change `$Version` to the exact version of your MSI. The generator reads Windows Installer metadata without running the installer. The following commands fetch only the checksum list from GitHub.

```powershell
$Version = '3.3.1'
$Asset = "Luma-$Version-x64.msi"
$Base = "https://github.com/kyomi-ml/Luma/releases/download/v$Version"
$Sums = (Invoke-WebRequest -Uri "$Base/SHA256SUMS.txt" -TimeoutSec 30).Content
if ($Sums -is [byte[]]) { $Sums = [Text.Encoding]::UTF8.GetString($Sums) }
$Pattern = '^([A-Fa-f0-9]{64})\s+' + [regex]::Escape($Asset) + '$'
$Rows = @($Sums -split '\r?\n' | Where-Object { $_ -cmatch $Pattern })
if ($Rows.Count -ne 1) { throw 'Expected one checksum for the selected MSI.' }
$Hash = ($Rows[0] -split '\s+')[0]
$Set = & ./scripts/build-winget.ps1 -Version $Version -ExpectedSha256 $Hash
$Manifest = $Set.ManifestDirectory
winget validate --manifest $Manifest --disable-interactivity
if ($LASTEXITCODE) { throw 'Manifest validation failed.' }
```

Use `-MsiPath` to select an MSI outside the default folder and `-OutputRoot` to change the destination. The generator can operate offline with a previously verified SHA-256 value. The default destination is `release/winget/manifests/k/kyomi-ml/noctlume/<version>/`. Repeated runs with identical inputs leave existing files intact. Choose a new output root if the target already contains a different manifest or extra files.

## Install or upgrade

[Installation from a local manifest](https://learn.microsoft.com/en-us/windows/package-manager/winget/install) requires administrator approval of that WinGet feature. The scripts leave WinGet settings unchanged. If local manifests are disabled, open the MSI directly. When installing from a manifest, WinGet downloads the MSI from GitHub even if you have already checked a local copy.

For a first installation, run

```powershell
winget install --manifest $Manifest --scope user --interactive
```

To [upgrade](https://learn.microsoft.com/en-us/windows/package-manager/winget/upgrade), obtain or generate the validated set for the newer version and point `$Manifest` to its directory. If WinGet cannot match the previous installation, open the newer MSI from GitHub as the same Windows user. The MSI upgrades earlier MSI installations. Legacy Setup and Portable copies remain separate.

```powershell
winget upgrade --manifest $Manifest --interactive
```

Launch **Luma** using your chosen shortcut. If you skipped both shortcuts, press **Win + R** and enter `%LOCALAPPDATA%\Programs\noctlume MSI\noctlume.exe`. Check the version, profile and library. To remove the application, use **Settings → Apps → Installed apps → Luma**. Removing it preserves your files and profile.

## Release checks

After setting `$Version` and verifying `$Hash`, run this command from the repository root.

```powershell
pwsh -NoProfile -File ./scripts/check-winget.ps1 -Version $Version -ExpectedSha256 $Hash
```

The check covers the version, architecture, publisher, upgrade family, file count, download URL, checksum, repeated generation and refusal to overwrite other files. It then validates all three files with WinGet. Installation, upgrade and removal are exercised separately on a disposable Windows runner. See the [manifest format](https://learn.microsoft.com/en-us/windows/package-manager/package/manifest) for details.
