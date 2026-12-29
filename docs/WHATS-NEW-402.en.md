# Luma 4.0.2 for Windows

[Download the x64 MSI](https://github.com/kyomi-ml/Luma/releases/download/v4.0.2/Luma-4.0.2-x64.msi) · [SHA-256](https://github.com/kyomi-ml/Luma/releases/download/v4.0.2/SHA256SUMS.txt) · [English guide](../README.en.md)

## Give a track your own title and cover

Open **About this track → Edit**, choose an image or type a new title, then select **Save**. This works for your files and Yandex Music tracks. Luma stores your choices in the local profile and leaves file tags and the online catalogue intact. You can restore either value separately.

To upload a recording you own, sign in and choose **Upload to Yandex Music → Review track** on the track. To review a batch, start from **My files**. Confirm the destination before sending the original files. Keep the originals on your computer for offline listening.

## What happens when the connection drops

Luma remembers playlists and likes in your profile after syncing. You can open a saved list without a connection and play local files and linked local versions. A catalogue track with no local copy still needs internet. Offline downloads made by the official Yandex Music app stay in that app.

With preloading enabled, the player prepares up to two upcoming tracks in memory. It retries interrupted streams where possible. Changing the queue also changes which tracks it prepares.

## A quieter player

Search opens without a command prompt. Type `>` for commands. Selectors expand from their controls, and the seek bar uses a smaller, denser wave. Interface sounds have been removed. The headphone test still plays a tone when you start it.

These changes target the native Rust player. The optional classic interface has a different feature set. The Windows installer is unsigned. Compare the downloaded MSI against the linked SHA-256 file before running it.
