use super::{Command, Events, Snapshot, Status};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::sync::{Arc, LazyLock};
use windows::{
    Foundation::{TimeSpan, TypedEventHandler},
    Media::{
        MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs,
        SystemMediaTransportControls as Transport, SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsButtonPressedEventArgs as Press,
        SystemMediaTransportControlsTimelineProperties as Timeline,
    },
    Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference},
    Win32::{Foundation::HWND, System::WinRT::ISystemMediaTransportControlsInterop},
    core::{Result, factory},
};

const TICKS: f64 = 10_000_000.0;

// WebView2 chooses its transport when the environment is created. If we
// leave that transport enabled, a later WinRT retry must not add another.
pub(crate) static USE_NATIVE_TRANSPORT: LazyLock<bool> =
    LazyLock::new(|| factory::<Transport, ISystemMediaTransportControlsInterop>().is_ok());

pub(super) fn time(seconds: f64) -> TimeSpan {
    TimeSpan {
        Duration: (seconds * TICKS).round() as i64,
    }
}

pub(super) struct Controls {
    transport: Transport,
    button: i64,
    seek: Option<i64>,
    pub(super) active: bool,
}
impl Controls {
    pub fn open(hwnd: HWND, events: &Arc<Events>) -> Option<Self> {
        if !*USE_NATIVE_TRANSPORT {
            return None;
        }
        Self::attach(hwnd, events).ok()
    }

    fn attach(hwnd: HWND, events: &Arc<Events>) -> Result<Self> {
        let api = factory::<Transport, ISystemMediaTransportControlsInterop>()?;
        // SAFETY: hwnd is the live top-level main window owned by this
        // process. This call runs on its own UI apartment before win.show().
        let transport: Transport = unsafe { api.GetForWindow(hwnd)? };
        transport.SetIsEnabled(false)?;
        let sink = Arc::downgrade(events);
        let button = transport.ButtonPressed(&TypedEventHandler::<Transport, Press>::new(
            move |_, args| {
                if let Some(target) = sink.upgrade() {
                    let key = args.ok()?.Button()?;
                    match key {
                        Button::Play => target.request(Command::Play),
                        Button::Pause | Button::Stop => target.request(Command::Pause),
                        Button::Next => target.request(Command::Next),
                        Button::Previous => target.request(Command::Previous),
                        _ => {}
                    }
                }
                Ok(())
            },
        ))?;
        let sink = Arc::downgrade(events);
        let seek = transport
            .PlaybackPositionChangeRequested(&TypedEventHandler::<
                Transport,
                PlaybackPositionChangeRequestedEventArgs,
            >::new(move |_, args| {
                if let Some(target) = sink.upgrade() {
                    let position = args.ok()?.RequestedPlaybackPosition()?.Duration as f64 / TICKS;
                    target.request(Command::Seek(position));
                }
                Ok(())
            }))
            .ok();
        Ok(Self {
            transport,
            button,
            seek,
            active: false,
        })
    }

    pub fn clear(&mut self) {
        self.active = false;
        let _ = self.transport.SetIsEnabled(false);
        let _ = self
            .transport
            .SetPlaybackStatus(MediaPlaybackStatus::Closed);
        if let Ok(display) = self.transport.DisplayUpdater() {
            let _ = display.ClearAll();
            let _ = display.Update();
        }
    }

    pub fn update(&mut self, old: &Snapshot, view: &Snapshot) -> Result<()> {
        // A queue restored at startup must not take over another application's media keys.
        if view.status == Status::Stopped {
            self.clear();
            return Ok(());
        }
        if !self.active && view.status != Status::Playing {
            return Ok(());
        }
        let changed = !self.active
            || old.epoch != view.epoch
            || old.serial != view.serial
            || old.private != view.private
            || old.title != view.title
            || old.artist != view.artist
            || old.album != view.album;
        if changed || old.line != view.line {
            let display = self.transport.DisplayUpdater()?;
            // A lyric update keeps the existing thumbnail, timeline and
            // transport identity. A new recording still clears all fields.
            if changed {
                display.ClearAll()?;
                display.SetType(MediaPlaybackType::Music)?;
            }
            let music = display.MusicProperties()?;
            if changed {
                music.SetTitle(&view.title.as_str().into())?;
                music.SetAlbumTitle(&view.album.as_str().into())?;
            }
            music.SetArtist(&view.display_artist().into())?;
            display.Update()?;
        }
        let status = match view.status {
            Status::Stopped => MediaPlaybackStatus::Closed,
            Status::Playing => MediaPlaybackStatus::Playing,
            Status::Loading => MediaPlaybackStatus::Changing,
            Status::Paused => MediaPlaybackStatus::Paused,
        };
        let controls = &self.transport;
        // SMTC requires both halves of the play/pause button to be enabled.
        // PlaybackStatus selects the glyph, and Events filters stale presses.
        let transport = view.can_play || view.can_pause;
        if changed || (old.can_play || old.can_pause) != transport {
            controls.SetIsPlayEnabled(transport)?;
            controls.SetIsPauseEnabled(transport)?;
        }
        if changed || old.can_next != view.can_next {
            controls.SetIsNextEnabled(view.can_next)?
        }
        if changed || old.can_previous != view.can_previous {
            controls.SetIsPreviousEnabled(view.can_previous)?
        }
        if changed || old.status != view.status {
            controls.SetPlaybackStatus(status)?
        }
        if changed || old.rate != view.rate {
            let _ = controls.SetPlaybackRate(view.rate);
        }
        #[cfg(feature = "qa")]
        super::probe::flag("seekHook", self.seek.is_some());
        if self.seek.is_some() {
            #[cfg(feature = "qa")]
            super::probe::result("timelineHr", &self.timeline(view));
            #[cfg(not(feature = "qa"))]
            let _ = self.timeline(view);
        }
        if !self.active {
            controls.SetIsEnabled(true)?;
            self.active = true;
        }
        Ok(())
    }

    fn timeline(&self, view: &Snapshot) -> Result<()> {
        let props = Timeline::new()?;
        props.SetStartTime(time(0.0))?;
        props.SetEndTime(time(view.duration))?;
        props.SetMinSeekTime(time(0.0))?;
        props.SetMaxSeekTime(time(if view.can_seek { view.duration } else { 0.0 }))?;
        props.SetPosition(time(view.position))?;
        self.transport.UpdateTimelineProperties(&props)
    }

    pub fn art(&self, image: &RandomAccessStreamReference) -> Result<()> {
        let display = self.transport.DisplayUpdater()?;
        display.SetThumbnail(image)?;
        display.Update()
    }
}
impl Drop for Controls {
    fn drop(&mut self) {
        let _ = self.transport.RemoveButtonPressed(self.button);
        if let Some(token) = self.seek {
            let _ = self.transport.RemovePlaybackPositionChangeRequested(token);
        }
        self.clear()
    }
}

pub(super) fn png(data: &str) -> Option<Vec<u8>> {
    if data.len() > 440_000 {
        return None;
    }
    let bytes = STANDARD.decode(data).ok()?;
    if bytes.len() > 320 * 1024
        || !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        || bytes.get(16..20) != Some(&256u32.to_be_bytes())
        || bytes.get(20..24) != Some(&256u32.to_be_bytes())
        || !bytes.ends_with(b"\0\0\0\0IEND\xaeB\x60\x82")
    {
        return None;
    }
    tauri::image::Image::from_bytes(&bytes).ok()?;
    Some(bytes)
}

// Only a bounded, already rasterized cover is accepted. No disk cache,
// filenames, app-owned file tokens or network locations cross this boundary.
pub(super) async fn image(data: &str) -> Option<RandomAccessStreamReference> {
    from_png(&png(data)?).await
}
pub(super) async fn from_png(bytes: &[u8]) -> Option<RandomAccessStreamReference> {
    let stream = InMemoryRandomAccessStream::new().ok()?;
    let writer = DataWriter::CreateDataWriter(&stream).ok()?;
    writer.WriteBytes(bytes).ok()?;
    if writer.StoreAsync().ok()?.await.ok()? as usize != bytes.len() {
        return None;
    }
    writer.DetachStream().ok()?;
    stream.Seek(0).ok()?;
    RandomAccessStreamReference::CreateFromStream(&stream).ok()
}
