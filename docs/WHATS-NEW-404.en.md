# Luma 4.0.4 for Windows

[Download the x64 MSI](https://github.com/kyomi-ml/Luma/releases/download/v4.0.4/Luma-4.0.4-x64.msi) · [SHA-256](https://github.com/kyomi-ml/Luma/releases/download/v4.0.4/SHA256SUMS.txt) · [English guide](../README.en.md)

## Listen while you work

Luma draws fewer frames when you leave the window open. The background and playback wave keep moving. Scroll, switch tabs or drag a control and the player speeds up immediately. Your existing animation and battery saver settings stay in effect.

To keep listening with the window closed, turn on **Settings → Integrations → Minimize to the system tray on close**. Click the red close button. Luma now waits for events in the tray, fixing a CPU spike that could occur even when paused. Click the tray icon to return.

## Artwork and playback

The same cover can be reused across the library and player. Luma keeps the current view ready and releases earlier screens’ artwork after three seconds in the background. Large pictures are decoded one at a time to limit peak memory use. Downloaded music and the disk cache are unaffected.

The equalizer calculates the live spectrum only when its graph is visible. Luma normally buffers 36 milliseconds of audio. If the buffer runs dry, the player increases the reserve to 72 milliseconds and up to 144 if it happens again. After eight seconds without interruptions, the buffer returns to normal.

![The 4.0.4 library at 125% with a local test profile](media/library-404.png)

## Updating

Install the MSI over Luma 4.0.3 or use **Settings → Storage** to check for updates. The installer is unsigned. Compare the downloaded file with the SHA-256 linked above.

[Previous release](WHATS-NEW-403.en.md) · [Report a problem](https://github.com/kyomi-ml/Luma/issues/new/choose)
