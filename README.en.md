<div align="center">

<img src="public/icon.png" width="92" height="92" alt="">

# Luma

**A Windows music player that starts with your music folder.**

[![Download the MSI for Windows x64](https://img.shields.io/badge/Download_MSI_for_Windows_x64-4.0.0-eeeeee?style=for-the-badge&labelColor=252525)](https://github.com/kyomi-ml/Luma/releases/download/v4.0.0/Luma-4.0.0-x64.msi)
[![Watch the video](https://img.shields.io/badge/Video_tour_3.2.2-30_seconds-373737?style=for-the-badge&labelColor=151515)](https://music.yukihoshi.online/preview-322.mp4)

[Русский](README.md) · [Website](https://music.yukihoshi.online) · [What’s new](CHANGELOG.md) · [Guide](docs/GUIDE.md) · [All releases](https://github.com/kyomi-ml/Luma/releases)

[![The Luma 4.0.0 native window with a sample library](docs/media/home-400-en.png)](docs/WHATS-NEW-400.en.md)

</div>

Add your recordings, choose your start screen and pick up at the exact second you left off. Local playback works offline without an account or invitation. If you use Yandex Music, you can mix catalog tracks and your own recordings in the same queue.

## Install on Windows x64

The [MSI](https://github.com/kyomi-ml/Luma/releases/download/v4.0.0/Luma-4.0.0-x64.msi) includes the player. Choose a Start menu shortcut (on by default), a desktop shortcut (off by default), both or neither. With both off, press **Win + R** and enter `%LOCALAPPDATA%\Programs\noctlume MSI\noctlume.exe`.

**Luma 4.0.0 runs on Rust.** The player renders its own window, decodes audio and reads your library in one process. A regular launch needs neither Node.js nor WebView2. Your existing queue, playlists, history and preferences carry over. [Learn about the upgrade and compatibility mode](docs/WHATS-NEW-400.en.md).

**Upgrading from noctlume?** Back up your profile, quit the player and run the new MSI over your existing installation. Older versions check the repository name, so they cannot install Luma automatically. Your library and settings stay in place. [Installation and repair](installer/README.md) · [Microsoft WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)

## Things to try

- **Share what you’re playing.** Start Discord on your PC. Under **Settings → Integrations**, turn on **Show track in Discord**. You can turn artwork off or add the current lyric line. [Smooth and Windows widgets](docs/WHATS-NEW-331.en.md#smooth-and-windows) use a single media session. For OBS and Rainmeter, try [local widget files](docs/WHATS-NEW-330.en.md#files-for-widgets).
- **Search in one place.** Press **Ctrl+K** and enter an artist or track. Sign in to Yandex Music to see your files and catalog tracks in one list. Private mode keeps searches on your computer.
- **Find artwork and lyrics.** After sign-in, the player uses tags from your own files to look for missing artwork. Open the lyrics view to look up words on Yandex Music. You can turn this off under **Settings → Account → Artwork and lyrics for my files**.
- **Bring your playlists.** Go to **Library → Playlists → From other apps** and open an export from Spotify, Apple Music, YouTube Music, VK or Yandex Music. Check which recordings are studio takes, live versions or remixes before saving.
- **Listen on your other devices.** Open **Settings → Account → My files in Yandex Music** and upload your recordings to a private playlist. The original files stay on your computer.
- **Tune your headphones.** Compare two sound profiles at the same point in a track. Assign your preferred profile to an output.

[What changed in 4.0.0](docs/WHATS-NEW-400.en.md) · [Feature index and limitations in Russian](docs/FEATURES-320.md)

## Find music for what you’re doing

Open **Sense** on Home, choose an activity and set a duration. The player builds a queue from your library. For songs with synced lyrics, select **Lyrics → Lyrics overlay** to keep the current line visible while you use other apps. At the end of the week, open **Statistics** to save a **Replay** card without artist names or track titles.

## A closer look

- **Put on a record.** Open the cover and choose Vinyl. Switch between black, graphite and silver, then use the album artwork as the center label.
- **Resize the window.** In compact mode, select More next to the queue for lyrics, the sleep timer and EQ.
- **Return to your mix.** Home shows your latest Sense mix and seven days of Replay. Expand the list to play the available tracks, or select a day on the chart. Private mode hides both summaries.
- **Organize an album.** Open the library check in My Files, select multiple tracks and preview the changes. The edits belong to your profile. The original audio files stay intact.
- **Fine-tune a band.** The parametric equalizer plots the response as you edit frequency, gain and Q. Bypass individual bands or compare the entire curve with PEQ off.
- **Search large collections.** Changing the search cancels the previous filter. Only the visible area and a small range around it need to render.

**Window controls** · Press **F11** or click the green button for full screen. Minimize to the taskbar, come back and exit full screen to return to your original window size. Sidebar navigation, the spinning record and the seek wave now move more smoothly.

**Luma updates** · Go to **Settings → Storage → Check for updates → Download update → Install and restart**. You can also enable automatic installation on exit.

[Widget examples](docs/WIDGETS.en.md) · [MSI updates and repair](installer/README.md) · [Change log](CHANGELOG.md)

## Vinyl, Sense and your own recordings

[![Silver vinyl. Watch the Luma 3.2.2 tour with sound](docs/media/vinyl-322.png)](https://music.yukihoshi.online/preview-322.mp4)

- Open the track from its cover and choose **Vinyl**. Click the record to pause or resume. Seek through the song and watch the needle follow.
- Type “Road trip for 27 minutes, no repeats from the last week” in **Sense**. The player interprets the request on your PC.
- If a song is missing from Yandex Music, press **Ctrl+K**, type the title and press **Enter**. On the **Tracks** tab, choose **Add files** or **Add folder** to add your own recording from this PC.
- Tune your headphones in **Settings → Equalizer**. Open **Settings → Sound → Signal path** to see which effects and output device are active.

## Make it yours

In **Settings → Interface**, add a [local widget](docs/WIDGETS.en.md) to Home. Save the [album organizer](examples/organize-albums.json) and open it from **Local widgets**. Review the actions before adding the card. Widgets are stored in the active profile and cannot run third-party code.

## Local music

Open the **Albums** or **Artists** tab in **Library**. The player uses the album artist for compilations and disc and track numbers for multi-disc releases. In **Library → Playlists → Import playlist**, you can open M3U, M3U8 and XSPF files. Track order and repeated entries are preserved.

## First launch

1. **[Download Luma-4.0.0-x64.msi](https://github.com/kyomi-ml/Luma/releases/download/v4.0.0/Luma-4.0.0-x64.msi)**, run the installer and open **Luma** from Start if you kept that shortcut. The native window uses Vulkan or DirectX 12. WebView2 is used for compatibility mode and importing a background saved by an earlier release.
2. The app starts in Russian. Choose **Настройки → Интерфейс → Язык интерфейса → English**. English is in beta. Some messages and system dialogs may still appear in Russian. Sense accepts English and Russian queries in either interface language. You can also use its preset buttons.
3. Open **My files → Add folder**. Review the tracks the player found and confirm the import. A folder with one album is a good starting point.
4. Click the cover in the list. Then click the track title at the bottom and select **Artwork**, **Vinyl** or **Lyrics**. Press `Esc` to return to the list.
5. On **Home**, click **Customize**. Reorder sections, hide the ones you don’t use and choose which page opens on startup.

> Back up your profile in Storage before upgrading. For compatibility with earlier versions, Luma still runs as `noctlume.exe` in Task Manager. Your profiles stay in `%LOCALAPPDATA%\nosociety-music` after you uninstall the app.

The build is unsigned. Compare the file’s hash with [SHA256SUMS.txt](https://github.com/kyomi-ml/Luma/releases/download/v4.0.0/SHA256SUMS.txt) on the release page. Open PowerShell in your download folder and run

```powershell
Get-FileHash .\Luma-4.0.0-x64.msi -Algorithm SHA256
```

## Things to try

| What you want to do | How it works |
| --- | --- |
| Make a mix that lasts until the end of your trip | In **Timed mix**, set a duration or an end time. The player accounts for tempo, playback speed and transitions. You can replace a suggested track manually. |
| Switch between headphones and speakers | Save your output and EQ settings. The player recalls the profile when you switch devices. You can enable normalization and adaptive transitions separately. |
| Organize a large collection | In **My files**, find duplicates, missing covers and files that have moved. Smart playlists update according to your rules. |
| Compare two masters | Open **More → Track version**. Choose a second file, adjust the start of the excerpt and switch between A and B. Your profile remembers your preference. |
| Learn a song | Select a line in synced lyrics to jump to it. Save the moment in your notes. |
| Share a playlist at home | Grant access to another profile on the same PC. The listener can play the playlist and save a copy. Only the owner can edit the original. |

<table>
<tr>
<td width="50%"><a href="docs/media/home-en.png"><img alt="Luma Home with My Wave" src="docs/media/home-en.png"></a><br><b>Home</b> · My Wave and recently played tracks</td>
<td width="50%"><a href="docs/media/library.png"><img alt="List of tracks from the computer" src="docs/media/library.png"></a><br><b>My files</b> · tracks on your computer</td>
</tr>
<tr>
<td width="50%"><a href="docs/media/queue.png"><img alt="The playback queue in the side panel" src="docs/media/queue.png"></a><br><b>Queue</b> · what plays next</td>
<td width="50%"><a href="docs/media/sound.png"><img alt="Frequency bands in the equalizer" src="docs/media/sound.png"></a><br><b>Sound</b> · EQ for headphones and speakers</td>
</tr>
<tr>
<td width="50%"><a href="docs/media/sense-en.png"><img alt="Mix settings in Sense" src="docs/media/sense-en.png"></a><br><b>Sense</b> · mixes by activity and duration</td>
<td width="50%"><a href="docs/media/replay-en.png"><img alt="Replay card with a listening history chart" src="docs/media/replay-en.png"></a><br><b>Replay</b> · when and how long you listened</td>
</tr>
</table>

## What needs a connection

**Your recordings in Yandex Music.** In **Settings → Account**, upload your files manually to the private **Luma · Мои файлы** playlist or opt in to automatic uploads. Existing playlists keep their names. Private listening pauses automatic uploads. [Upload guide in Russian](docs/YANDEX-FILES.md).

**Yandex Music.** Sign in with a code under **Settings → Account**. Catalog availability, audio quality and playback depend on your account and the service’s terms. Luma is an independent client. Signing in to Yandex Music does not enable uploads of your collection.

**Profile data.** Luma keeps playlists, the queue, listening history and preferences on this PC. To move a playlist to a second computer, export it as a CSV or JSON file without file paths, then match it against the other library. See [privacy and integrations](docs/PRIVACY.md) for what each optional service receives.

**Platforms.** Version 4.0.0 targets Windows x64. To use your phone as a remote on your local network, keep the player running on your PC.

## License

Starting with version 1.0.1, the project’s own code is licensed under the [GNU GPL v3](LICENSE). [Third-party components](THIRD_PARTY.md) have separate terms.

## Documentation

| For listeners | For developers |
| --- | --- |
| [Getting started, shortcuts and FAQs](docs/GUIDE.md) | [Building from source](docs/BUILD.md) |
| [Sound, mixes and statistics](docs/SOUND.md) | [Architecture and data storage](docs/ARCHITECTURE.md) |
| [Personal uploads to Yandex Music](docs/YANDEX-FILES.md) | [Local widgets](docs/WIDGETS.en.md) |
| [Data, permissions and removal](docs/PRIVACY.md) | [Tests](docs/TESTING.md) · [Contributing](docs/DEVELOPMENT.md) |
| [Report an issue](https://github.com/kyomi-ml/Luma/issues/new/choose) | [Third-party components](THIRD_PARTY.md) · [Security](SECURITY.md) |

[Download the Luma 3.2.2 video tour with sound](https://github.com/kyomi-ml/Luma/releases/download/v3.2.2/preview.mp4) · MP4, Full HD, 30 seconds.
