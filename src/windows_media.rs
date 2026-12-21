//! Native SMTC backend for unpackaged Win32 windows.
use std::{path::Path, time::Duration};
use souvlaki::{MediaControlEvent, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};
use windows::{core::{Interface, HSTRING, Result, Error, GUID, PROPVARIANT}, Foundation::{EventRegistrationToken, TimeSpan, TypedEventHandler}, Media::{SystemMediaTransportControls as Controls, SystemMediaTransportControlsButton as Button, MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControlsTimelineProperties}, Storage::{StorageFile, Streams::RandomAccessStreamReference}, Win32::{Foundation::HWND, System::{WinRT::{ISystemMediaTransportControlsInterop, RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED}, Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, IPersistFile}}, UI::Shell::{ IShellLinkW, ShellLink, PropertiesSystem::{IPropertyStore, PROPERTYKEY}}}};

pub struct MediaControls {
    inner: Controls,
    button: Option<EventRegistrationToken>,
    seek: Option<EventRegistrationToken>,
    duration: Duration,
}
fn span(d: Duration) -> TimeSpan { TimeSpan { Duration: (d.as_nanos()/100).min(i64::MAX as u128) as i64 } }
impl MediaControls {
    pub fn new(config: PlatformConfig<'_>) -> Result<Self> {
        let hwnd = config.hwnd.ok_or_else(|| Error::from_hresult(windows::core::HRESULT(0x80070057u32 as i32)))?;
        let factory = windows::core::factory::<Controls, ISystemMediaTransportControlsInterop>()?;
        let inner: Controls = unsafe { factory.GetForWindow(HWND(hwnd))? };
        inner.SetIsPlayEnabled(true)?;
        inner.SetIsPauseEnabled(true)?;
        inner.SetIsNextEnabled(true)?;
        inner.SetIsPreviousEnabled(true)?;
        inner.SetIsStopEnabled(true)?;
        Ok(Self { inner, button: None, seek: None, duration: Duration::ZERO })
    }
    pub fn attach<F: Fn(MediaControlEvent) + Send + Sync + 'static>(&mut self, handler: F) -> Result<()> {
        let handler = std::sync::Arc::new(handler);
        let buttons = handler.clone();
        self.button = Some(self.inner.ButtonPressed(&TypedEventHandler::new(move |_, args: &Option<windows::Media::SystemMediaTransportControlsButtonPressedEventArgs>| {
            if let Some(args) = args {
                let event = match args.Button()? {
                    Button::Play => MediaControlEvent::Play, Button::Pause => MediaControlEvent::Pause,
                    Button::Next => MediaControlEvent::Next, Button::Previous => MediaControlEvent::Previous,
                    Button::Stop => MediaControlEvent::Stop, _ => return Ok(()),
                }; buttons(event);
            } Ok(())
        }))?);
        self.seek = Some(self.inner.PlaybackPositionChangeRequested(&TypedEventHandler::new(move |_, args: &Option<windows::Media::PlaybackPositionChangeRequestedEventArgs>| {
            if let Some(args) = args { let ticks = args.RequestedPlaybackPosition()?.Duration.max(0) as u64; handler(MediaControlEvent::SetPosition(MediaPosition(Duration::from_nanos(ticks.saturating_mul(100))))); } Ok(())
        }))?);
        Ok(())
    }
    pub fn set_metadata(&mut self, metadata: MediaMetadata<'_>) -> Result<()> {
        self.duration = metadata.duration.unwrap_or_default();
        let updater = self.inner.DisplayUpdater()?;
        updater.ClearAll()?;
        if metadata.title.is_none() { updater.Update()?; return self.inner.SetIsEnabled(false); }
        updater.SetType(MediaPlaybackType::Music)?;
        let music = updater.MusicProperties()?;
        music.SetTitle(&HSTRING::from(metadata.title.unwrap_or_default()))?;
        music.SetArtist(&HSTRING::from(metadata.artist.unwrap_or_default()))?;
        music.SetAlbumTitle(&HSTRING::from(metadata.album.unwrap_or_default()))?;
        updater.Update()?;
        self.inner.SetIsEnabled(true)
    }
    pub fn set_cover(&self, path: &Path) -> Result<()> {
        // Resolve a real StorageFile on a worker, not a file:// URI on the UI thread.
        let path = path.to_owned();
        let reference = std::thread::spawn(move || -> Result<RandomAccessStreamReference> {
            unsafe { RoInitialize(RO_INIT_MULTITHREADED)?; }
            let result = (|| {
                let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.to_string_lossy().as_ref()))?.get()?;
                RandomAccessStreamReference::CreateFromFile(&file)
            })();
            unsafe { RoUninitialize(); }
            result
        }).join().map_err(|_| Error::from_hresult(windows::core::HRESULT(0x80004005u32 as i32)))??;
        let updater = self.inner.DisplayUpdater()?;
        updater.SetThumbnail(&reference)?;
        updater.Update()
    }
    pub fn set_playback(&self, playback: MediaPlayback) -> Result<()> {
        let (status, position) = match playback {
            MediaPlayback::Playing { progress } => (MediaPlaybackStatus::Playing, progress),
            MediaPlayback::Paused { progress } => (MediaPlaybackStatus::Paused, progress),
            _ => (MediaPlaybackStatus::Stopped, None),
        };
        self.inner.SetPlaybackStatus(status)?;
        if let Some(MediaPosition(position)) = position {
            let timeline = SystemMediaTransportControlsTimelineProperties::new()?;
            timeline.SetStartTime(span(Duration::ZERO))?;
            timeline.SetMinSeekTime(span(Duration::ZERO))?;
            timeline.SetEndTime(span(self.duration))?;
            timeline.SetMaxSeekTime(span(self.duration))?;
            timeline.SetPosition(span(position.min(self.duration)))?;
            self.inner.UpdateTimelineProperties(&timeline)?;
        }
        Ok(())
    }
    pub fn detach(&mut self) -> Result<()> {
        if let Some(token) = self.button.take() { let _ = self.inner.RemoveButtonPressed(token); }
        if let Some(token) = self.seek.take() { let _ = self.inner.RemovePlaybackPositionChangeRequested(token); }
        self.inner.SetIsEnabled(false)
    }
}
impl Drop for MediaControls { fn drop(&mut self) { let _ = self.detach(); } }

pub fn register_shortcut(exe: &Path, id: &str) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    let folder = std::env::var_os("APPDATA").ok_or_else(|| Error::from_hresult(windows::core::HRESULT(0x80070003u32 as i32)))?;
    let path = std::path::PathBuf::from(folder).join("Microsoft/Windows/Start Menu/Programs/Pulse Music.lnk");
    let wide = |p: &Path| p.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<_>>();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = (|| -> Result<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let target = wide(exe);
            link.SetPath(PCWSTR(target.as_ptr()))?;
            link.SetIconLocation(PCWSTR(target.as_ptr()), 0)?;
            let store: IPropertyStore = link.cast()?;
            let key = PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };
            let value = PROPVARIANT::from(id);
            store.SetValue(&key, &value)?;
            store.Commit()?;
            let persist: IPersistFile = link.cast()?;
            persist.Save(PCWSTR(wide(&path).as_ptr()), true)
        })();
        CoUninitialize();
        result
    }
}
