use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use souvlaki::{MediaControlEvent, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};
#[cfg(not(windows))]
use souvlaki::MediaControls;
#[cfg(windows)]
#[path = "windows_media.rs"]
mod windows_media;
#[cfg(windows)]
use windows_media::MediaControls;
use std::{sync::mpsc::{self, Receiver}, time::Duration};
use tray_icon::{TrayIcon, TrayIconBuilder, menu::{Menu, MenuItem, MenuEvent}};

#[derive(Clone, Copy)]
pub enum MediaCommand { Toggle, Play, Pause, Next, Previous, Stop, Seek(f32) }
#[derive(Clone, Copy)]
pub enum Command { Media(MediaCommand), Toggle, Play, Pause, Next, Previous, Stop, Seek(f32), Show, Quit }

#[cfg(windows)]
fn restore_window(window: usize) {
    use std::ffi::c_void;
    #[link(name = "user32")]
    extern "system" {
        fn IsIconic(hwnd: *mut c_void) -> i32;
        fn ShowWindow(hwnd: *mut c_void, command: i32) -> i32;
        fn SetForegroundWindow(hwnd: *mut c_void) -> i32;
    }
    let hwnd = window as *mut c_void;
    unsafe {
        // SW_RESTORE for minimised windows; SW_SHOW preserves maximised windows.
        ShowWindow(hwnd, if IsIconic(hwnd) != 0 { 9 } else { 5 });
        SetForegroundWindow(hwnd);
    }
}

pub fn icon_rgba() -> Vec<u8> {
    let mut pixels = Vec::with_capacity(64 * 64 * 4);
    let line = [(9.,33.),(20.,33.),(27.,16.),(36.,48.),(43.,30.),(55.,30.)];
    for y in 0..64 { for x in 0..64 {
        let (x,y) = (x as f32 + 0.5,y as f32 + 0.5);
        let d = line.windows(2).map(|p| { let (a,b) = (p[0],p[1]); let (dx,dy) = (b.0-a.0,b.1-a.1); let t = (((x-a.0)*dx+(y-a.1)*dy)/(dx*dx+dy*dy)).clamp(0.,1.); ((x-a.0-t*dx).powi(2)+(y-a.1-t*dy).powi(2)).sqrt() }).fold(f32::INFINITY,f32::min);
        let edge = ((x-32.).powi(2)+(y-32.).powi(2)).sqrt();
        pixels.extend_from_slice(if edge > 31. { &[0,0,0,0] } else if d < 2.7 { &[56,30,114,255] } else { &[208,188,255,255] });
    }}
    pixels
}

pub struct Desktop {
    controls: Option<MediaControls>,
    tray: Option<TrayIcon>,
    rx: Receiver<Command>,
    pub media_error: Option<String>,
    pub tray_error: Option<String>,
    last_track: Option<String>,
    last_state: Option<(bool,bool,u64)>,
    last_duration: Option<u64>,
    cover_url: Option<String>,
    cover_file: Option<std::path::PathBuf>,
    artwork_failed: bool,
    cover_track: Option<String>,
}
impl Desktop {
    pub fn new(ctx: &egui::Context, frame: &eframe::Frame) -> Self {
        let (tx,rx) = mpsc::channel();
        let hwnd = match frame.window_handle().ok().map(|h| h.as_raw()) {
            Some(RawWindowHandle::Win32(h)) => Some(h.hwnd.get() as *mut std::ffi::c_void),
            _ => None,
        };
        let media_tx = tx.clone(); let repaint = ctx.clone();
        let media = MediaControls::new(PlatformConfig { dbus_name: "pulse_player", display_name: "Pulse Music", hwnd }).and_then(|mut c| {
            c.attach(move |event| {
                let command = match event {
                    MediaControlEvent::Play => MediaCommand::Play, MediaControlEvent::Pause => MediaCommand::Pause,
                    MediaControlEvent::Toggle => MediaCommand::Toggle, MediaControlEvent::Next => MediaCommand::Next,
                    MediaControlEvent::Previous => MediaCommand::Previous, MediaControlEvent::Stop => MediaCommand::Stop,
                    MediaControlEvent::SetPosition(p) => MediaCommand::Seek(p.0.as_secs_f32()), _ => return,
                }; let _ = media_tx.send(Command::Media(command)); repaint.request_repaint();
            })?; Ok(c)
        });
        let (controls,media_error) = match media { Ok(c) => (Some(c),None), Err(e) => (None,Some(format!("{e:?}"))) };
        let tray_result = (|| -> Result<TrayIcon,String> {
            #[cfg(target_os="linux")]
            gtk::init().map_err(|e| e.to_string())?;
            let menu = Menu::new();
            let items = [("Show Pulse",Command::Show),("Play / pause",Command::Toggle),("Previous",Command::Previous),("Next",Command::Next),("Quit",Command::Quit)];
            let mut actions = Vec::new();
            for (label,cmd) in items { let item = MenuItem::new(label,true,None); menu.append(&item).map_err(|e| e.to_string())?; actions.push((item.id().clone(),cmd)); }
            let icon = tray_icon::Icon::from_rgba(icon_rgba(),64,64).map_err(|e| e.to_string())?;
            let tray = TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("Pulse Music").with_icon(icon).build().map_err(|e| e.to_string())?;
            let repaint = ctx.clone();
            // A hidden native window may not receive a redraw until it is shown.
            #[cfg(windows)]
            let window = hwnd.map(|h| h as usize);
            MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
                if let Some((_,cmd)) = actions.iter().find(|(id,_)| id == &event.id) {
                    let _ = tx.send(*cmd);
                    #[cfg(windows)]
                    if matches!(cmd, Command::Show | Command::Quit) {
                        if let Some(window) = window { restore_window(window); }
                    }
                    repaint.request_repaint();
                }
            }));
            Ok(tray)
        })();
        let (tray,tray_error) = match tray_result { Ok(t) => (Some(t),None), Err(e) => (None,Some(e)) };
        Self { controls,tray,rx,media_error,tray_error,last_track:None,last_state:None,last_duration:None,cover_url:None,cover_file:None,artwork_failed:false,cover_track:None }
    }
    pub fn has_tray(&self) -> bool { self.tray.is_some() }
    pub fn commands(&self) -> Vec<Command> {
        #[cfg(target_os="linux")]
        if self.has_tray() { for _ in 0..32 { if !gtk::events_pending() { break; } gtk::main_iteration_do(false); } }
        self.rx.try_iter().collect()
    }
    pub fn publish(&mut self, track: Option<&crate::library::Track>, playing: bool, position: f32, duration: f32, enabled: bool) {
        let Some(c) = &mut self.controls else { return; };
        let track = track.filter(|_| enabled);
        let key = track.map(|t| t.path.to_string_lossy().into_owned());
        let duration = if duration.is_finite() { duration.max(0.0) } else { 0.0 };
        let duration_key = (duration * 1000.0) as u64;
        if self.cover_track != key {
            self.cover_track = key.clone();
            self.cover_url = None;
            self.artwork_failed = false;
            if let Some(path) = self.cover_file.take() { let _ = std::fs::remove_file(path); }
            if let Some(t) = track {
                if let Some((path, url)) = media_cover(&t.path) {
                    self.cover_file = Some(path);
                    self.cover_url = Some(url);
                }
            }
            self.last_duration = None;
        }
        if self.last_track != key || self.last_duration != Some(duration_key) {
            let metadata = |cover_url| match track {
                Some(t) => MediaMetadata { title: Some(&t.title), artist: Some(&t.artist), album: Some(&t.album), duration: Some(Duration::from_secs_f32(duration)), cover_url, ..Default::default() },
                None => MediaMetadata::default(),
            };
            match c.set_metadata(metadata(None)) {
                Ok(()) => {
                    self.media_error = None;
                    if !self.artwork_failed {
                        if let Some(url) = self.cover_url.as_deref() {
                            #[cfg(not(windows))]
                            let artwork_result = c.set_metadata(metadata(Some(url)));
                            #[cfg(windows)]
                            let artwork_result = match self.cover_file.as_deref() {
                                Some(path) => c.set_cover(path),
                                None => Ok(()),
                            };
                            #[cfg(windows)]
                            let _ = url;
                            if let Err(e) = artwork_result {
                                self.artwork_failed = true;
                                let message = format!("Artwork rejected: {e:?}");
                                eprintln!("Pulse SMTC/MPRIS: {message}");
                                self.media_error = Some(message);
                                // Restore the known-good text metadata after an artwork failure.
                                if let Err(e) = c.set_metadata(metadata(None)) {
                                    self.media_error = Some(format!("Metadata recovery failed: {e:?}"));
                                    return;
                                }
                            }
                        }
                    }
                    self.last_duration = Some(duration_key);
                    self.last_track = key;
                    self.last_state = None;
                }
                Err(e) => {
                    let message = format!("Metadata update failed: {e:?}");
                    if self.media_error.as_deref() != Some(&message) { eprintln!("Pulse SMTC/MPRIS: {message}"); }
                    self.media_error = Some(message);
                }
            }
        }
        let state = (track.is_some(), playing && track.is_some(), position.max(0.) as u64);
        if self.last_state != Some(state) {
            let progress = Some(MediaPosition(Duration::from_secs(state.2)));
            match c.set_playback(if !state.0 { MediaPlayback::Stopped } else if state.1 { MediaPlayback::Playing { progress } } else { MediaPlayback::Paused { progress } }) {
                Ok(()) => self.last_state = Some(state),
                Err(e) => self.media_error = Some(format!("Playback state update failed: {e:?}")),
            }
        }
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        if let Some(mut c) = self.controls.take() {
            let _ = c.set_playback(MediaPlayback::Stopped);
            let _ = c.set_metadata(MediaMetadata::default());
            let _ = c.detach();
        }
        if let Some(path) = self.cover_file.take() { let _ = std::fs::remove_file(path); }
    }
}

fn media_cover(track: &std::path::Path) -> Option<(std::path::PathBuf, String)> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let image = crate::library::cover(track)?;
    let dir = dirs::cache_dir()?.join("pulse-player").join("media-art");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("{}-{}.png", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    image.save(&path).ok()?;
    let absolute = path.to_str()?.replace('\\', "/");
    let mut url = if absolute.starts_with('/') { String::from("file://") } else { String::from("file:///") };
    for b in absolute.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/:".contains(&b) { url.push(b as char); }
        else { url.push_str(&format!("%{b:02X}")); }
    }
    Some((path, url))
}

#[cfg(windows)]
pub fn register_app_identity() {
    use std::os::windows::process::CommandExt;
    #[link(name = "shell32")]
    extern "system" { fn SetCurrentProcessExplicitAppUserModelID(id: *const u16) -> i32; }
    const ID: &str = "PulseMusic.Player";
    let Ok(exe) = std::env::current_exe() else { return; };
    let icon = format!("{},0", exe.display());
    let key = format!(r"HKCU\Software\Classes\AppUserModelId\{ID}");
    for (name, value) in [("DisplayName", "Pulse Music"), ("IconUri", icon.as_str())] {
        let result = std::process::Command::new("reg.exe")
            .args(["add", &key, "/v", name, "/t", "REG_SZ", "/d", value, "/f"])
            .creation_flags(0x08000000).output();
        if !matches!(result, Ok(ref output) if output.status.success()) {
            eprintln!("Pulse: application identity registration failed for {name}");
            return;
        }
    }
    let id: Vec<u16> = ID.encode_utf16().chain(std::iter::once(0)).collect();
    let result = unsafe { SetCurrentProcessExplicitAppUserModelID(id.as_ptr()) };
    if let Err(e) = windows_media::register_shortcut(&exe, ID) { eprintln!("Pulse Start menu registration: {e:?}"); }
    if result < 0 { eprintln!("Pulse: application identity HRESULT {result:#x}"); }
}
#[cfg(not(windows))]
pub fn register_app_identity() {}
