<div align="center">

<img src="public/icon.png" width="92" height="92" alt="">

# noctlume

**A Windows music player that starts with your music folder.**

[![Download the MSI for Windows x64](https://img.shields.io/badge/Download_MSI_for_Windows_x64-3.2.2-eeeeee?style=for-the-badge&labelColor=252525)](https://github.com/kyomi-ml/noctlume/releases/download/v3.2.2/noctlume-3.2.2-x64.msi)
[![Watch the video](https://img.shields.io/badge/Watch_the_tour-30_seconds-373737?style=for-the-badge&labelColor=151515)](https://music.yukihoshi.online/preview-300.mp4)

[Русский](README.md) · [Website](https://music.yukihoshi.online) · [What’s new](CHANGELOG.md) · [Guide](docs/GUIDE.md) · [All releases](https://github.com/kyomi-ml/noctlume/releases)

[![noctlume running on Windows. Click to watch the full video](docs/media/preview.gif)](https://music.yukihoshi.online/preview-300.mp4)

</div>

Add your recordings, choose your start screen and pick up at the exact second you left off. Local playback works offline without an account or invitation. If you use Yandex Music, you can mix catalog tracks and your own recordings in the same queue.

## Install on Windows x64

The [MSI](https://github.com/kyomi-ml/noctlume/releases/download/v3.2.2/noctlume-3.2.2-x64.msi) includes the player. Choose a Start menu shortcut (on by default), a desktop shortcut (off by default), both or neither. With both off, press **Win + R** and enter `%LOCALAPPDATA%\Programs\noctlume MSI\noctlume.exe`.

Close the player before upgrading. Install over the previous MSI to keep your library and settings. [First run, repair and removal](installer/README.md) · [Microsoft WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)

## Things to try

- **Search in one place.** Press **Ctrl+K** and enter an artist or track. Sign in to Yandex Music to see your files and catalog tracks in one list. Private mode keeps searches on your computer.
- **Find artwork and lyrics.** After sign-in, the player uses tags from your own files to look for missing artwork. Open the lyrics view to look up words on Yandex Music. You can turn this off under **Settings → Account → Artwork and lyrics for my files**.
- **Bring your playlists.** Go to **Playlists → From other apps** and open an export from Spotify, Apple Music, YouTube Music, VK or Yandex Music. Check which recordings are studio takes, live versions or remixes before saving.
- **Listen on your other devices.** Open **Settings → Account → My files in Yandex Music** and upload your recordings to a private playlist. The original files stay on your computer.
- **Tune your headphones.** Compare two sound profiles at the same point in a track. Assign your preferred profile to an output.

[What changed in 3.2.2](docs/WHATS-NEW-322.en.md) · [Feature index and limitations in Russian](docs/FEATURES-320.md)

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

**Updates** · Go to **Settings → Storage → Check for updates → Download update → Install and restart**. You can also enable automatic installation on exit. On 3.0.2 or earlier, close noctlume and run the new MSI once.

[Widget examples](docs/WIDGETS.en.md) · [MSI updates and repair](installer/README.md) · [Change log](CHANGELOG.md)

## Vinyl, Sense and queue handoff

[![Silver vinyl. Watch the 3.0.0 tour with sound](docs/media/vinyl-300.png)](https://music.yukihoshi.online/preview-300.mp4)

- Open the track from its cover and choose **Vinyl**. Click the record to pause or resume. Seek through the song and watch the needle follow.
- Type “Road trip for 27 minutes, no repeats from the last week” in **Sense**. The player interprets the request on your PC.
- Enable [queue sync](docs/CLOUD.md) to pick up at the same position on another PC. Cloud access requires an invitation and Yandex ID.
- Play a local stereo integer PCM WAV with [WASAPI Direct](docs/SOUND.md). Turn down your amplifier first. This mode bypasses player effects and can take exclusive control of the device.

## Make it yours

In **Settings → Interface**, add a [local widget](docs/WIDGETS.en.md) to Home. Save the [album organizer](examples/organize-albums.json) and open it from **Local widgets**. Review the actions before adding the card. Widgets are stored in the active profile and cannot run third-party code.

## Local music

Open the **Albums** or **Artists** tab in **Library**. The player uses the album artist for compilations and disc and track numbers for multi-disc releases. In **Playlists**, you can open M3U, M3U8 and XSPF files. Track order and repeated entries are preserved.

## First launch

1. **[Download noctlume-3.2.2-x64.msi](https://github.com/kyomi-ml/noctlume/releases/download/v3.2.2/noctlume-3.2.2-x64.msi)**, run the installer and open **noctlume (MSI)** from Start if you kept that shortcut. You’ll need Microsoft Edge WebView2.
2. The app starts in Russian. Choose **Настройки → Интерфейс → Язык интерфейса → English**. English is in beta. Some messages and system dialogs may still appear in Russian. Sense accepts English and Russian queries in either interface language. You can also use its preset buttons.
3. Open **My files → Add folder**. Review the tracks the player found and confirm the import. A folder with one album is a good starting point.
4. Click the cover in the list. Then click the track title at the bottom and select **Artwork**, **Vinyl** or **Lyrics**. Press `Esc` to return to the list.
5. On **Home**, click **Customize**. Reorder sections, hide the ones you don’t use and choose which page opens on startup.

> Back up your profile in Storage before upgrading. Uninstalling leaves your data under `%LOCALAPPDATA%\nosociety-music`.

The build is unsigned. Compare the file’s hash with [SHA256SUMS.txt](https://github.com/kyomi-ml/noctlume/releases/download/v3.2.2/SHA256SUMS.txt) on the release page. Open PowerShell in your download folder and run

```powershell
Get-FileHash .\noctlume-3.2.2-x64.msi -Algorithm SHA256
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
<td width="50%"><a href="docs/media/home-en.png"><img alt="Home and personal mixes" src="docs/media/home-en.png"></a><br><b>Home</b> · your sections in your preferred order</td>
<td width="50%"><a href="docs/media/library.png"><img alt="Library view" src="docs/media/library.png"></a><br><b>Library</b> · collections and playlists</td>
</tr>
<tr>
<td width="50%"><a href="docs/media/queue.png"><img alt="Open playback queue" src="docs/media/queue.png"></a><br><b>Queue</b> · what plays next</td>
<td width="50%"><a href="docs/media/sound.png"><img alt="Sound settings" src="docs/media/sound.png"></a><br><b>Sound</b> · settings for your device</td>
</tr>
<tr>
<td width="50%"><a href="docs/media/sense-en.png"><img alt="a 30-minute mix for the road" src="docs/media/sense-en.png"></a><br><b>Sense</b> · a 30-minute mix for the road</td>
<td width="50%"><a href="docs/media/replay-en.png"><img alt="your listening recap in one card" src="docs/media/replay-en.png"></a><br><b>Replay</b> · your listening recap in one card</td>
</tr>
</table>

## What needs a connection

**Your recordings in Yandex Music.** In **Settings → Account**, upload your files manually to the private **noctlume · Мои файлы** playlist or opt in to automatic uploads. Existing cloud permissions do not enable Yandex uploads. Private listening pauses automatic uploads. [Upload guide in Russian](docs/YANDEX-FILES.md).

**Yandex Music.** Sign in with a code under **Settings → Account**. Catalog availability, audio quality and playback depend on your account and the service’s terms. noctlume is an independent client. Signing in to Yandex Music does not enable uploads of your collection.

**noctlume Cloud.** An invitation and a Yandex ID let you share playlists, the queue and playback position between PCs. Existing copies stay available. This client no longer sends new audio files to the noctlume server. [Cloud features and limits](docs/CLOUD.md).

**Platforms.** Version 3.2.2 targets Windows x64. To use your phone as a remote on your local network, keep the player running on your PC.

## License

Starting with version 1.0.1, the project’s own code is licensed under the [GNU GPL v3](LICENSE). [Third-party components](THIRD_PARTY.md) have separate terms.

## Documentation

| For listeners | For developers |
| --- | --- |
| [Getting started, shortcuts and FAQs](docs/GUIDE.md) | [Building from source](docs/BUILD.md) |
| [Sound, mixes and statistics](docs/SOUND.md) | [Architecture and data storage](docs/ARCHITECTURE.md) |
| [Cloud and access from multiple PCs](docs/CLOUD.md) | [Cloud setup and API](cloud/README.md) |
| [Data, permissions and removal](docs/PRIVACY.md) | [Tests](docs/TESTING.md) · [Contributing](docs/DEVELOPMENT.md) |
| [Report an issue](https://github.com/kyomi-ml/noctlume/issues/new/choose) | [Third-party components](THIRD_PARTY.md) · [Security](SECURITY.md) |

The video shows version 3.0.0 with a demo library. Turn on the sound to hear the original instrumental track and the player’s button sounds. [Download the Full HD video](https://github.com/kyomi-ml/noctlume/releases/download/v3.2.2/preview.mp4).
