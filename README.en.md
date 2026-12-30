<div align="center">

<img src="public/icon.png" width="82" height="82" alt="">

# Luma

**Your local collection and Yandex Music in one queue.**

A native Rust music player for Windows x64. Play your files offline without an account.

### [↓ Download Luma 4.0.3 for Windows](https://github.com/kyomi-ml/Luma/releases/download/v4.0.3/Luma-4.0.3-x64.msi)

[SHA-256](https://github.com/kyomi-ml/Luma/releases/download/v4.0.3/SHA256SUMS.txt) · [What's new](docs/WHATS-NEW-403.en.md) · [Releases](https://github.com/kyomi-ml/Luma/releases) · [Русский](README.md)

[![Luma 4 showing the sample library in the native Windows player](docs/media/home-400-en.png)](docs/media/home-400-en.png)

</div>

Start with a folder of favorite albums. Queue a studio recording from Yandex Music next to the live version you keep on disk. Luma remembers your queue and playback position between sessions.

**4.0.3 fixes a black strip that could stay on the desktop during playback.** Enable **Settings → Integrations → Minimize to the system tray on close**, then close the player with the red button. Click the Luma icon in the notification area to bring the window back. The player also draws icons and round buttons from vector paths.

[Custom covers, track titles and offline playback](docs/WHATS-NEW-402.en.md).

## Install on Windows x64

1. Download the [Windows installer](https://github.com/kyomi-ml/Luma/releases/download/v4.0.3/Luma-4.0.3-x64.msi) and choose your shortcuts. By default, the installer adds Luma to the Start menu only.
2. Open **My files → Add folder**, review the tracks, then click a cover to play.
3. Press **Ctrl + K** and type a song or artist. To include Yandex Music results, sign in with a code under **Settings → Account**.
4. Choose **Customize home** to rearrange albums and playlists, hide sections and pick your starting page.

To switch languages, open **Настройки → Интерфейс → Язык интерфейса** and choose English. Some service messages and system dialogs may still use Russian.

## Inside the player

| I want to… | Try this |
| --- | --- |
| Move a playlist | Open **Library → Playlists → Import** and select an exported list or paste text. Check ambiguous matches before saving. Luma matches titles and artists against available recordings. |
| Plan a trip | Ask **Sense** for a 27-minute driving mix without repeats from last week. The mix is built on your PC. |
| Follow the words | Open the lyrics view and select **Floating lyrics**. Tracks with timings show the current line above other windows. |
| Switch between headphones and speakers | Pick a device under **Settings → Sound**, compare EQ and effect settings, then save an output profile. |
| Share what's playing | Choose what Discord and Windows media controls can show under **Settings → Integrations**. See [widgets](docs/WIDGETS.en.md) for additional options. |
| Look back at a month | Open listening statistics in **History**, choose a period and export your **Replay** card as a PNG. It omits song and artist names. |

## Moving to Rust

The window, playback engine, library and search run in one process. A normal launch needs neither Node.js nor WebView2. The glass navigation, rotating vinyl and animated seek bar are part of the native player.

| Measured on the same PC | 3.4.0 | 4.0.0 |
| --- | ---: | ---: |
| Memory on Home, empty library | 169.05 MiB | **83.18 MiB** |
| Memory on Home, 100,000 tracks | 254.66 MiB | **219.81 MiB** |
| Warm launch with 100,000 tracks | 1,257 ms | **532 ms** |
| Installer size | 44.0 MiB | **21.1 MiB** |

Medians of three warm launches on Windows x64. Memory is the combined private working set of the player and its child processes. The large fixture contained metadata only. Artwork, playback and backgrounds affect memory use. [Measurement notes in Russian](docs/TESTING.md#замеры-памяти-и-запуска).

## Updates and privacy

Open **Settings → Storage → Check for updates**. You can also enable installation on exit. To upgrade manually, back up your profile, quit Luma including its tray process and run the new MSI over your existing installation. Use the manual route when upgrading from noctlume.

Your playlists, queue, preferences and history stay on this PC. Uploading personal recordings to Yandex Music is a separate choice. Private mode keeps search local and pauses automatic uploads. Luma is an independent client. Catalog access and audio quality depend on your account and the service terms.

<details>
<summary><b>Verify the MSI and check compatibility</b></summary>

The installer is unsigned. From the download folder, run this command in PowerShell and compare the result with [SHA256SUMS.txt](https://github.com/kyomi-ml/Luma/releases/download/v4.0.3/SHA256SUMS.txt). If they differ, discard the download.

```powershell
Get-FileHash .\Luma-4.0.3-x64.msi -Algorithm SHA256
```

Hardware rendering uses Vulkan or DirectX 12. If graphics fail, try [compatibility mode](docs/WHATS-NEW-400.en.md#graphics-and-compatibility) with `--classic`. This mode and migration of some older backgrounds require WebView2. Time stretching and reverb may sound different.

The executable remains `noctlume.exe` and the data folder remains `%LOCALAPPDATA%\nosociety-music` for compatibility. If you skip both shortcuts, press **Win + R** and enter `%LOCALAPPDATA%\Programs\noctlume MSI\noctlume.exe`.

</details>

## Documentation

[Getting started (RU)](docs/GUIDE.md) · [Installer and recovery (RU)](installer/README.md) · [Privacy (RU)](docs/PRIVACY.md) · [Changelog (RU)](CHANGELOG.md)

[Build (RU)](docs/BUILD.md) · [Architecture (RU)](docs/ARCHITECTURE.md) · [Tests (RU)](docs/TESTING.md) · [Contributing](CONTRIBUTING.md) · [Report an issue](https://github.com/kyomi-ml/Luma/issues/new/choose) · [Security](SECURITY.md)

Since 1.0.1, Luma's own code is licensed under the [GNU GPL v3](LICENSE). [Third-party components](THIRD_PARTY.md) have their own licenses.
