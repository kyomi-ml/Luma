# Luma 4.0.1 for Windows x64

[Download the MSI](https://github.com/kyomi-ml/Luma/releases/download/v4.0.1/Luma-4.0.1-x64.msi) · [SHA-256](https://github.com/kyomi-ml/Luma/releases/download/v4.0.1/SHA256SUMS.txt) · [Русский](NATIVE.md)

## Yandex Music artwork

If the player showed a disc icon in place of a track cover after the move to Rust, install 4.0.1 and reopen the same playlist. You can keep the library and your existing sign-in.

- Tracks served from either Yandex Music image domain now show their artwork. If a thumbnail request fails, Luma can try the other domain once.
- Playlist covers can include a numeric revision. Links with unrelated parameters remain blocked.
- When the queue is restored before the artwork arrives, the player updates the cover without restarting the song or moving the playback position.
- The same Yandex Music cover format works in the Windows media session and Discord integration when sharing is enabled.

## How to update

In **Settings → Storage**, check for updates, download the new version and choose **Install and restart**. To install manually, save a profile backup, close Luma including its tray process and run the [Windows installer](https://github.com/kyomi-ml/Luma/releases/download/v4.0.1/Luma-4.0.1-x64.msi) over the existing installation. The MSI is unsigned. [Verify its checksum](../README.en.md#updates-and-privacy) before opening it.

[What changed in the Rust player](WHATS-NEW-400.en.md) · [Compatibility mode](WHATS-NEW-400.en.md#graphics-and-compatibility) · [Report an issue](https://github.com/kyomi-ml/Luma/issues/new/choose)
