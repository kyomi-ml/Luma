# What’s new in Luma 3.3.0 for Windows

Open **Settings → Integrations** to choose where to show the current track and lyric line. Each destination has its own lyrics switch, off by default.

## Discord

Start the Discord desktop app, turn on **Show track in Discord** and play a song. Luma uses its built-in public application ID. You can enter your own Application ID under **Advanced**. You don’t need a token or password.

Turn on **Current lyric in Discord** to show words in the Rich Presence activity card. Your personal Discord status stays the same. Luma waits at least four seconds between successive lyric updates, so it can skip short lines. Pausing hides the card. If your friends can’t see it, check activity sharing in Discord.

## Smooth and Windows

If another player is active, select Luma as your music source in Smooth 0.6.0. Turn on **Current lyric in Smooth and Windows** in Luma. **Every app reading the Windows media session will see the line in place of the artist.** The title stays visible. Pausing or reaching a section without lyrics brings back the artist. Some widgets may shorten long lines.

This works through the Windows media session. You can keep your existing Smooth app and leave widget files off.

## Files for widgets

In **Settings → Integrations → Widget files**, turn on **Write current track info** and play a song. Copy the file paths from Luma or open `%LOCALAPPDATA%\Luma` in File Explorer. For a text source in OBS or Rainmeter, select `now-playing.txt` for the artist and track title. To display the current line, turn on **Write current lyric** and select `lyrics.txt`. The lyrics file is empty on pause.

For custom widgets, `now-playing.json` contains the title, artist, album, playback state, position and duration in seconds, speed, current line and an update timestamp. Hide the widget if the file disappears or `updatedAt` is more than 12 seconds old. It’s a Unix timestamp in milliseconds.

Luma shares timed lyrics from the catalogue or audio tags. Text imported or edited in the lyrics editor stays private. Private listening hides track details and removes the widget files. Other apps with access to the folder can read and copy these files while sharing is on. After a crash, files may remain until Luma restarts.

## Install or update

- **From Luma 3.2.3**, go to **Settings → Storage → Check for updates**. Choose **Download update**, then **Install and restart**.
- **From noctlume**, back up your profile, quit the player and run the [Luma 3.3.0 MSI](https://github.com/kyomi-ml/Luma/releases/download/v3.3.0/Luma-3.3.0-x64.msi) over the existing installation. Older versions check the repository name and cannot update automatically.
- **First installation** requires Windows x64 and Microsoft Edge WebView2 Runtime. The MSI is unsigned. Compare its SHA-256 with the [release checksums](https://github.com/kyomi-ml/Luma/releases/download/v3.3.0/SHA256SUMS.txt) before running it.

[Installation guide](../README.en.md#install-on-windows-x64) · [Luma 3.2.3 release notes](WHATS-NEW-323.en.md) · [Video tour of Luma 3.2.2 with sound](https://github.com/kyomi-ml/Luma/releases/download/v3.2.2/preview.mp4)
