# What’s new in noctlume 3.2.1 for Windows

Press **Ctrl+K** to find music or run a command. To switch the interface to English, open **Настройки → Интерфейс → Язык интерфейса** and choose **English**.

## Start with your own music

Open **My files → Add folder**, choose a music folder and review the scan. Click **Add to library**. You can play local files and match exported playlists without an account.

In **Search → On this device → Tracks**, try `Kino` or `rbyj` to find “Кино”. Local search checks transliteration, keyboard layout and your own tags. Exact matches come first. In large libraries, changing your query cancels the previous index search. **Ctrl+K** suggestions also allow one typo in a word of four letters or more, including swapped letters as in “книо”.

For Yandex Music, open **Settings → Account → Sign in with a code**. Yandex is the only sign-in provider. Some catalog features require a subscription. Access to noctlume Cloud requires a separate invitation.

## Bring playlists from six apps

Go to **Playlists → On this PC → From other apps**. The importer supports exported lists from **Spotify**, **Apple Music / iTunes**, **YouTube Music**, **VK**, **Yandex Music** and **SoundCloud**. Under **How to prepare your list**, choose the source app for file tips. The importer matches titles and artists against your library. It leaves the original playlist untouched and doesn’t download audio from the source app.

1. Select **File → Choose file**. Unzip any archive first. The limit is 8 MiB and 50,000 rows. For a spreadsheet, choose **Paste text**, paste the artist and title columns, then click **Review list**.
2. If the file contains several lists, choose **Playlist in file**. Under **Show rows → Review**, check remixes and compare **Live** with **Studio** and **Explicit** with **Clean**. If only one recording has an edition label, choose the right match yourself. For **Missing** entries, open a row and use **Search library**. YouTube exports containing only video IDs need manual matching.
3. If you’re signed in, you can select **Search Yandex**. Check the phrases before choosing **Send queries**. Only those phrases go to Yandex Music, up to 20 per batch. Your file, paths, links and IDs stay on this PC.
4. Choose **Create playlist** to save the matched tracks in order, including intentional repeats. If a playlist in this profile already has the same name and tracks in the same order, noctlume asks before making another copy. Choose **Keep existing** or **Create a copy**.

If some tracks were missing when you saved, reopen the full original list in the same profile. Check **Show rows → Gaps**, choose **Complete playlist** and confirm with **Add tracks**. New matches go into their original positions. If you’ve changed the saved selection or order, you can keep your edits and save a separate copy.

To move a list to another PC, open **Playlists → On this PC → Export playlist**, select **JSON · without paths** and click **Save as…**. The file contains track details. Import it on the other PC to find matching recordings there.

## Play public SoundCloud links

In **Search → SoundCloud**, paste a full public track or playlist URL and click **Open player**. For a text search, **Search on website** opens SoundCloud in your browser. Paste a result link back into noctlume. If WASAPI has exclusive use of your device, select **Use shared audio** first.

The official SoundCloud player pauses your main queue. Starting the queue again closes the widget. You don’t need a SoundCloud account for public links. Playback requires internet access and depends on whether the artist allows embedding. Some recordings offer only a preview. The widget uses its own controls and bypasses noctlume’s EQ, offline storage and cloud.

Use **Save link** to bookmark a track. For several URLs, close the player, clear the search box and open **My links → Add links**. Paste one public URL per line, then choose **Check → Add**. Bookmarks stay in this profile. noctlume has no access to private SoundCloud likes or playlists and cannot write changes back to SoundCloud.

Filter imported bookmarks by **People**, **Likes** or **Reposts**. They don’t sync with your SoundCloud account. **More on SoundCloud → Similar tracks** opens the current track’s page in your browser, where SoundCloud may show recommendations.

## Find something new and shape the queue

Open **Home → My Wave → Discover** with shared Windows audio. Each card starts a preview of up to 30 seconds. Use the arrow keys to browse cards. Choose **Play from the start** or **Add to queue**.

Press **Ctrl+K**, type `>` and choose **Open queue**. In **Queue options**, **Remove suggestions** clears automatic picks while keeping your manual additions. For a bedtime timer, press **Ctrl+K**, type `>` and choose **Sleep in 30 minutes**.

## Compare two headphone settings

1. Start a familiar track. In **Settings → Equalizer → Sound profiles**, enter a name and click **Save sound**.
2. Choose **10 bands**, lower 125 Hz by 2 dB and save a second profile. Select the first one under **My profile** and click **Apply**. Use **A/B** to compare the same passage. Choose your favorite under **My profile** and click **Assign to output**.
3. For more consistent volume, turn on **Settings → Effects → Volume normalization**. Set **Normalization mode** to **LUFS · Measured** and try −16 LUFS. While local files are being measured, the player adjusts gain as you listen.

The 6- and 12-band layouts share settings at matching frequencies. The 10-, 15- and 31-band layouts each keep their own edits after you first select them.

Check **Settings → Sound → Signal path** if you can’t hear a change. WASAPI shows the confirmed device. With shared Windows audio, you’ll see the default device, but the actual output is unconfirmed. WASAPI Direct bypasses EQ and effects.

Turn on **Pause when the output device disconnects or changes** in **Settings → Sound** to resume manually after every switch. With shared audio, playback still pauses if the output is unavailable or the player’s volume on the new device exceeds 25%.

## Play a continuous album

Turn on **Settings → Playback → Gapless playback · preload tracks** or **Adaptive transitions**. Play consecutive tracks from the same album in your library at **1×** through shared Windows audio. Turn off shuffle, track repeat and A–B repeat. If you trim silence, enable **Preserve album pauses**.

Gapless playback requires local mono or stereo WAV files with 16-, 24- or 32-bit integer PCM. Each track must be at least half a second long. Both sample rates must match the player’s processing rate, up to 48 kHz. Other formats, streams, WASAPI Exclusive or a late preload can leave a gap. WASAPI Direct stops after one file.

## Adjust motion and see your listening stats

In **Settings → Interface**, turn off **Background motion** to keep the backdrop still while buttons and panels animate. In **Settings → Performance**, select **Try for 10 seconds** to preview power saving.

Open **Statistics → Open Replay**, select **Month** and pick a month with recorded plays. Use **Save PNG** or **Copy image**. The card omits names and track titles.

## Connect a second PC

In **Settings → Account → noctlume Cloud**, enter a **Device name** and choose **Connect with Yandex ID**. Sign in with the same Yandex account in your browser. Check the device name and enter the six-digit code shown on your PC. Return to the player and click **I entered the code**. On first connection, enter the administrator’s **Invitation** and click **Confirm**.

Repeat on your second PC with its own code. To include local tracks, upload them first from the original PC. **Automatically upload all my files** sends files owned by your profile to noctlume Cloud. Enable it only for music you have permission to store. Turn on **Sync personal playlists on this PC** on both computers.

## Listen privately

Turn on **Settings → Account → Private listening**. The player stops saving new history, your queue and playback position. It pauses Discord status and automatic cloud transfers. Windows media controls hide track details. Earlier history and downloaded files remain. Online services still receive requests when you use them. Turn off automatic uploads separately if you want them to stay off after private listening ends.
