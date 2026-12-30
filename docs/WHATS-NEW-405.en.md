# Luma 4.0.5 for Windows

[Download the x64 MSI](https://github.com/kyomi-ml/Luma/releases/download/v4.0.5/Luma-4.0.5-x64.msi) · [SHA-256](https://github.com/kyomi-ml/Luma/releases/download/v4.0.5/SHA256SUMS.txt) · [English guide](../README.en.md)

## Playback and controls

Seek while a song is loading and playback starts at the last position you chose. Pausing during a crossfade preserves both tracks. Replay starts at the beginning even when silence trimming shortened the previous play. Skipping ahead in the queue also updates which request plays next.

Press Esc to close the top panel without losing the selection underneath. Tab to the volume or position slider and use the arrow keys to adjust it. Luma now respects the Windows transparency setting. Delayed media commands and likes from the tray can no longer land on the next song.

## Library and privacy

Clearing history removes the last mix. Restoring a backup keeps automatic metadata lookup disabled if you turned it off. Saved volume and equalizer settings for an output are now specific to each profile. **Check your output preset after updating.** Older shared presets do not identify their owner, so Luma keeps them on disk without automatically applying the old EQ.

Luma retries interrupted playlist downloads and stops offering a cached playlist after Yandex Music revokes access. Enabling private listening stops further files from being sent. Files already accepted by the service stay there.

## Updating

Run the MSI over your current installation. The installer is unsigned. [Compare the SHA-256 checksum before running it](../README.en.md#install-on-windows-x64). Cancelling an update prevents automatic installation on exit. If another program is holding the installer open, Luma lets you retry removal.
