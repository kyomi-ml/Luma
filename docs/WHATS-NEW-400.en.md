# Luma 4.0.0 for Windows

[Download the x64 MSI](https://github.com/kyomi-ml/Luma/releases/download/v4.0.0/Luma-4.0.0-x64.msi) · [SHA-256](https://github.com/kyomi-ml/Luma/releases/download/v4.0.0/SHA256SUMS.txt) · [Русский](NATIVE.md)

![Luma 4.0.0 running with the sample library](media/home-400-en.png)

## What changes when you open Luma

The default desktop app now renders the window, decodes audio, handles playback and reads the library in Rust. It opens your existing SQLite profile. A normal session runs without a Node.js worker or a WebView2 window. Cover art, playlist imports and large queues are prepared off the UI thread or in small batches.

The silver navigation lens follows your pointer when dragged. The seek bar keeps moving independently of the beat. Windows motion settings still apply. The rail collapses to icons when the window is narrow.

- Open **My files** to add tracks or folders. Local playback needs no account.
- Press **Ctrl + K** to search. If you connect Yandex Music, results from the service appear alongside your files. Private mode keeps search local.
- Open **Library → Playlists → Import** to import playlists. Review alternate recordings before saving.
- Open **Settings → Sound** to select your audio output. Review equalizer settings and effects before raising the volume.
- In **Settings → Integrations**, choose what other apps can see. Discord, system media controls, the local widget, OBS and the phone remote still use your sharing preferences.
- From **History**, open Replay, choose a period and export the card on your computer.

## Upgrade from 3.4.0

1. Save a profile backup in Storage settings. Keep a separate copy of the original audio files.
2. Quit Luma, including its tray process. Download the MSI above. The Windows build is unsigned. Compare the output of the following command with the checksum on the release page.
3. Run the new installer over the existing installation using the same Windows account. Open Luma and check your playlists, playback position and output settings.

```powershell
Get-FileHash .\Luma-4.0.0-x64.msi -Algorithm SHA256
```

The installer retains the existing Windows shortcuts. The application still uses `%LOCALAPPDATA%\nosociety-music` for user data. Keep both `profile\v5` and `profile\v6`. The former may contain a Yandex sign-in and artwork. The latter holds the SQLite databases. Very old browser storage and custom backgrounds from the previous interface can require a hidden, temporary WebView2 reader during migration. The original browser data stays in place. Uploads to Yandex Music follow your existing settings.

## Graphics and compatibility

Use Windows x64 with Vulkan or DirectX 12. Software rendering can be substantially slower and uses simpler backgrounds. Media Foundation playback of custom video backgrounds depends on the codecs installed in Windows.

If you have a rendering issue or want to compare audio processing, quit Luma completely and open its previous interface for one session. It shares the profile and Rust services and needs the [Microsoft WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/).

```powershell
& "$env:LOCALAPPDATA\Programs\noctlume MSI\noctlume.exe" --classic
```

The regular Start menu shortcut opens the native player again. The two paths have different decoders and audio processing, so time stretching and reverb can sound different. Catalog availability depends on your Yandex account and the provider.

[Build instructions](BUILD.md) · [Verification](TESTING.md) · [Report an issue](https://github.com/kyomi-ml/Luma/issues)
