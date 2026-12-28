# What’s new in Luma 3.3.1 for Windows

Luma now appears once in Windows media controls. Previously, the embedded browser could register a second copy of the same track. When Windows selected that copy, Smooth and other widgets could miss lyric updates.

The fix takes effect each time you open Luma. You can keep using your existing shortcut and your current version of Smooth.

## Smooth and Windows

1. In Luma, open **Settings → Integrations** and turn on **Current lyric in Smooth and Windows**.
2. Play a track with timed lyrics from the catalogue or audio tags. The title stays visible while each new line replaces the artist’s name. Pausing restores the artist.
3. If another player is also running, check that Smooth is showing Luma.

Every app reading Luma’s Windows media session can see the line while sharing is on. The switch is off by default. [Discord activity](WHATS-NEW-330.en.md#discord) and [widget files for OBS and Rainmeter](WHATS-NEW-330.en.md#files-for-widgets) have separate controls.

## Install or update

- **From Luma 3.2.2, 3.2.3 or 3.3.0**, go to **Settings → Storage → Check for updates**. Choose **Download update**, then **Install and restart**.
- **From noctlume**, back up your profile, quit the player and run the [Luma 3.3.1 MSI](https://github.com/kyomi-ml/Luma/releases/download/v3.3.1/Luma-3.3.1-x64.msi) over the existing installation.
- **First installation** requires Windows x64 and Microsoft Edge WebView2 Runtime. The MSI is unsigned. Compare its SHA-256 with the [release checksums](https://github.com/kyomi-ml/Luma/releases/download/v3.3.1/SHA256SUMS.txt) before running it.

[Installation guide](../README.en.md#install-on-windows-x64) · [Luma 3.3.0 release notes](WHATS-NEW-330.en.md) · [Video tour of Luma 3.2.2 with sound](https://github.com/kyomi-ml/Luma/releases/download/v3.2.2/preview.mp4)
