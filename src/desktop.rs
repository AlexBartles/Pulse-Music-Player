use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use souvlaki::{MediaControlEvent, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection};
#[cfg(not(windows))]
use souvlaki::MediaControls;
#[cfg(windows)]
#[path = "windows_media.rs"]
mod windows_media;
#[cfg(windows)]
use windows_media::MediaControls;
use std::{
    path::PathBuf,
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc, Mutex,
    },
    time::Duration,
};

#[cfg(target_os = "linux")]
use ksni::blocking::TrayMethods;
#[cfg(not(target_os = "linux"))]
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DisplayBackend {
    Wayland,
    X11,
    Windows,
    MacOs,
    Unknown,
}

impl DisplayBackend {
    pub fn label(self) -> &'static str {
        match self {
            Self::Wayland => "Wayland (native)",
            Self::X11 => "X11 / XWayland",
            Self::Windows => "Win32",
            Self::MacOs => "AppKit",
            Self::Unknown => "Unknown",
        }
    }
}

#[derive(Clone, Copy)]
pub enum MediaCommand {
    Toggle,
    Play,
    Pause,
    Next,
    Previous,
    Stop,
    Seek(f32),
    SeekBy(f32),
    SetVolume(f32),
    Raise,
    Quit,
}

#[derive(Clone)]
pub enum Command {
    Media(MediaCommand),
    OpenUri(String),
    Toggle,
    Play,
    Pause,
    Next,
    Previous,
    Stop,
    Seek(f32),
    Show,
    Quit,
}

fn detect_backend(frame: &eframe::Frame) -> DisplayBackend {
    match frame.window_handle().ok().map(|h| h.as_raw()) {
        Some(RawWindowHandle::Wayland(_)) => DisplayBackend::Wayland,
        Some(RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)) => DisplayBackend::X11,
        Some(RawWindowHandle::Win32(_) | RawWindowHandle::WinRt(_)) => DisplayBackend::Windows,
        Some(RawWindowHandle::AppKit(_) | RawWindowHandle::UiKit(_)) => DisplayBackend::MacOs,
        _ => DisplayBackend::Unknown,
    }
}

fn request_repaint(repaint: &Arc<Mutex<Option<egui::Context>>>) {
    if let Ok(guard) = repaint.lock() {
        if let Some(ctx) = guard.as_ref() {
            ctx.request_repaint();
        }
    }
}

#[cfg(windows)]
fn restore_window(window: usize) {
    use std::ffi::c_void;
    #[link(name = "user32")]
    extern "system" {
        fn IsIconic(hwnd: *mut c_void) -> i32;
        fn ShowWindow(hwnd: *mut c_void, command: i32) -> i32;
        fn SetForegroundWindow(hwnd: *mut c_void) -> i32;
    }
    if window == 0 {
        return;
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
    let line = [(9., 33.), (20., 33.), (27., 16.), (36., 48.), (43., 30.), (55., 30.)];
    for y in 0..64 {
        for x in 0..64 {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = line
                .windows(2)
                .map(|p| {
                    let (a, b) = (p[0], p[1]);
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
                    ((x - a.0 - t * dx).powi(2) + (y - a.1 - t * dy).powi(2)).sqrt()
                })
                .fold(f32::INFINITY, f32::min);
            let edge = ((x - 32.).powi(2) + (y - 32.).powi(2)).sqrt();
            pixels.extend_from_slice(if edge > 31. {
                &[0, 0, 0, 0]
            } else if d < 2.7 {
                &[56, 30, 114, 255]
            } else {
                &[208, 188, 255, 255]
            });
        }
    }
    pixels
}

#[cfg(target_os = "linux")]
struct PulseTray {
    tx: Sender<Command>,
    repaint: Arc<Mutex<Option<egui::Context>>>,
    icon: Vec<ksni::Icon>,
    playing: bool,
    now_playing: Option<String>,
}

#[cfg(target_os = "linux")]
impl PulseTray {
    fn send(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
        request_repaint(&self.repaint);
    }
}

#[cfg(target_os = "linux")]
impl ksni::Tray for PulseTray {
    fn id(&self) -> String {
        "pulse-player".into()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::ApplicationStatus
    }

    fn title(&self) -> String {
        "Pulse Music".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icon.clone()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        let description = match &self.now_playing {
            Some(label) => {
                if self.playing {
                    label.clone()
                } else {
                    format!("{label} (Paused)")
                }
            }
            None => "Ready".into(),
        };
        ksni::ToolTip {
            title: "Pulse Music".into(),
            description,
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(Command::Show);
    }

    fn secondary_activate(&mut self, _x: i32, _y: i32) {
        self.send(Command::Toggle);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        let mut items = Vec::new();
        if let Some(track) = &self.now_playing {
            items.push(
                StandardItem {
                    label: track.replace('_', "__"),
                    enabled: false,
                    ..Default::default()
                }
                .into(),
            );
            items.push(MenuItem::Separator);
        }
        items.extend([
            StandardItem {
                label: "Show Pulse".into(),
                activate: Box::new(|this: &mut Self| this.send(Command::Show)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: if self.playing { "Pause" } else { "Play" }.into(),
                activate: Box::new(|this: &mut Self| this.send(Command::Toggle)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Previous".into(),
                activate: Box::new(|this: &mut Self| this.send(Command::Previous)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Next".into(),
                activate: Box::new(|this: &mut Self| this.send(Command::Next)),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|this: &mut Self| this.send(Command::Quit)),
                ..Default::default()
            }
            .into(),
        ]);
        items
    }
}

#[cfg(target_os = "linux")]
struct LinuxTray {
    handle: ksni::blocking::Handle<PulseTray>,
    update_tx: Sender<(bool, Option<String>)>,
}

#[cfg(target_os = "linux")]
fn build_linux_tray(
    tx: Sender<Command>,
    repaint: Arc<Mutex<Option<egui::Context>>>,
) -> Result<LinuxTray, String> {
    let mut argb = icon_rgba();
    for i in (0..argb.len()).step_by(4) {
        argb[i..i + 4].rotate_right(1);
    }
    let tray = PulseTray {
        tx,
        repaint,
        icon: vec![ksni::Icon {
            width: 64,
            height: 64,
            data: argb,
        }],
        playing: false,
        now_playing: None,
    };
    let sandboxed =
        std::env::var_os("FLATPAK_ID").is_some() || std::path::Path::new("/.flatpak-info").exists();
    let handle = tray
        .disable_dbus_name(sandboxed)
        .spawn()
        .map_err(|e| e.to_string())?;
    let (update_tx, update_rx) = mpsc::channel::<(bool, Option<String>)>();
    let updater_handle = handle.clone();
    std::thread::spawn(move || {
        while let Ok(mut latest) = update_rx.recv() {
            while let Ok(newer) = update_rx.try_recv() {
                latest = newer;
            }
            let (playing, now_playing) = latest;
            if updater_handle
                .update(move |t| {
                    t.playing = playing;
                    t.now_playing = now_playing;
                })
                .is_none()
            {
                break;
            }
        }
    });
    Ok(LinuxTray { handle, update_tx })
}

pub struct Desktop {
    backend: DisplayBackend,
    repaint: Arc<Mutex<Option<egui::Context>>>,
    controls: Option<MediaControls>,
    #[cfg(target_os = "linux")]
    tray: Option<LinuxTray>,
    #[cfg(not(target_os = "linux"))]
    tray: Option<TrayIcon>,
    #[cfg(windows)]
    window_hwnd: Arc<std::sync::atomic::AtomicUsize>,
    rx: Receiver<Command>,
    pub media_error: Option<String>,
    pub tray_error: Option<String>,
    last_track: Option<String>,
    last_state: Option<(bool, bool, u64)>,
    last_duration: Option<u64>,
    #[cfg(not(windows))]
    last_volume: Option<u32>,
    #[cfg(target_os = "linux")]
    last_tray_state: Option<(bool, Option<String>)>,
    cover_url: Option<String>,
    cover_file: Option<PathBuf>,
    artwork_failed: bool,
    cover_track: Option<String>,
    cover_dirty: bool,
    cover_tx: Sender<(String, Option<(PathBuf, String)>)>,
    cover_rx: Receiver<(String, Option<(PathBuf, String)>)>,
}

impl Desktop {
    pub fn new(ctx: &egui::Context, frame: &eframe::Frame) -> Self {
        let (tx, rx) = mpsc::channel();
        let (cover_tx, cover_rx) = mpsc::channel();
        let backend = detect_backend(frame);
        let repaint = Arc::new(Mutex::new(Some(ctx.clone())));
        let hwnd = match frame.window_handle().ok().map(|h| h.as_raw()) {
            Some(RawWindowHandle::Win32(h)) => Some(h.hwnd.get() as *mut std::ffi::c_void),
            _ => None,
        };
        #[cfg(windows)]
        let window_hwnd = Arc::new(std::sync::atomic::AtomicUsize::new(
            hwnd.map(|h| h as usize).unwrap_or(0),
        ));

        let media_tx = tx.clone();
        let media_repaint = repaint.clone();
        let media = MediaControls::new(PlatformConfig {
            dbus_name: "pulse_player",
            display_name: "Pulse Music",
            hwnd,
        })
        .and_then(|mut c| {
            c.attach(move |event| {
                match event {
                    MediaControlEvent::OpenUri(uri) => {
                        let _ = media_tx.send(Command::OpenUri(uri));
                    }
                    other => {
                        let command = match other {
                            MediaControlEvent::Play => MediaCommand::Play,
                            MediaControlEvent::Pause => MediaCommand::Pause,
                            MediaControlEvent::Toggle => MediaCommand::Toggle,
                            MediaControlEvent::Next => MediaCommand::Next,
                            MediaControlEvent::Previous => MediaCommand::Previous,
                            MediaControlEvent::Stop => MediaCommand::Stop,
                            MediaControlEvent::SetPosition(p) => {
                                MediaCommand::Seek(p.0.as_secs_f32())
                            }
                            MediaControlEvent::SeekBy(direction, offset) => {
                                let delta = offset.as_secs_f32();
                                MediaCommand::SeekBy(match direction {
                                    SeekDirection::Forward => delta,
                                    SeekDirection::Backward => -delta,
                                })
                            }
                            MediaControlEvent::SetVolume(v) => MediaCommand::SetVolume(v as f32),
                            MediaControlEvent::Raise => MediaCommand::Raise,
                            MediaControlEvent::Quit => MediaCommand::Quit,
                            _ => return,
                        };
                        let _ = media_tx.send(Command::Media(command));
                    }
                }
                request_repaint(&media_repaint);
            })?;
            Ok(c)
        });
        let (controls, media_error) = match media {
            Ok(c) => (Some(c), None),
            Err(e) => (None, Some(format!("{e:?}"))),
        };

        #[cfg(target_os = "linux")]
        let tray_result = build_linux_tray(tx, repaint.clone());

        #[cfg(not(target_os = "linux"))]
        let tray_result = (|| -> Result<TrayIcon, String> {
            let menu = Menu::new();
            let items = [
                ("Show Pulse", Command::Show),
                ("Play / pause", Command::Toggle),
                ("Previous", Command::Previous),
                ("Next", Command::Next),
                ("Quit", Command::Quit),
            ];
            let mut actions = Vec::new();
            for (label, cmd) in items {
                let item = MenuItem::new(label, true, None);
                menu.append(&item).map_err(|e| e.to_string())?;
                actions.push((item.id().clone(), cmd));
            }
            let icon =
                tray_icon::Icon::from_rgba(icon_rgba(), 64, 64).map_err(|e| e.to_string())?;
            let tray = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("Pulse Music")
                .with_icon(icon)
                .build()
                .map_err(|e| e.to_string())?;

            let menu_tx = tx.clone();
            let menu_repaint = repaint.clone();
            #[cfg(windows)]
            let menu_hwnd = window_hwnd.clone();
            MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
                if let Some((_, cmd)) = actions.iter().find(|(id, _)| id == &event.id) {
                    let _ = menu_tx.send(cmd.clone());
                    #[cfg(windows)]
                    if matches!(cmd, Command::Show | Command::Quit) {
                        restore_window(menu_hwnd.load(std::sync::atomic::Ordering::Relaxed));
                    }
                    request_repaint(&menu_repaint);
                }
            }));

            let click_tx = tx;
            let click_repaint = repaint.clone();
            #[cfg(windows)]
            let click_hwnd = window_hwnd.clone();
            TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
                let show = matches!(
                    event,
                    TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    } | TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                );
                if show {
                    let _ = click_tx.send(Command::Show);
                    #[cfg(windows)]
                    restore_window(click_hwnd.load(std::sync::atomic::Ordering::Relaxed));
                    request_repaint(&click_repaint);
                }
            }));

            Ok(tray)
        })();

        let (tray, tray_error) = match tray_result {
            Ok(t) => (Some(t), None),
            Err(e) => (None, Some(e)),
        };

        Self {
            backend,
            repaint,
            controls,
            tray,
            #[cfg(windows)]
            window_hwnd,
            rx,
            media_error,
            tray_error,
            last_track: None,
            last_state: None,
            last_duration: None,
            #[cfg(not(windows))]
            last_volume: None,
            #[cfg(target_os = "linux")]
            last_tray_state: None,
            cover_url: None,
            cover_file: None,
            artwork_failed: false,
            cover_track: None,
            cover_dirty: false,
            cover_tx,
            cover_rx,
        }
    }

    pub fn attach_ui(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        self.backend = detect_backend(frame);
        if let Ok(mut guard) = self.repaint.lock() {
            *guard = Some(ctx.clone());
        }
        #[cfg(windows)]
        if let Some(RawWindowHandle::Win32(h)) = frame.window_handle().ok().map(|h| h.as_raw()) {
            self.window_hwnd
                .store(h.hwnd.get() as usize, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub fn detach_ui(&mut self) {
        if let Ok(mut guard) = self.repaint.lock() {
            *guard = None;
        }
    }

    pub fn is_wayland(&self) -> bool {
        self.backend == DisplayBackend::Wayland
    }

    pub fn backend_name(&self) -> &'static str {
        self.backend.label()
    }

    pub fn tray_backend_name(&self) -> &'static str {
        if cfg!(target_os = "linux") {
            "StatusNotifierItem (D-Bus)"
        } else {
            "tray-icon"
        }
    }

    pub fn has_tray(&self) -> bool {
        self.tray.is_some()
    }

    pub fn commands(&self) -> Vec<Command> {
        self.rx.try_iter().collect()
    }

    pub fn publish(
        &mut self,
        track: Option<&crate::library::Track>,
        playing: bool,
        position: f32,
        duration: f32,
        volume: f32,
        enabled: bool,
    ) {
        #[cfg(target_os = "linux")]
        if let Some(tray) = &self.tray {
            let label = track.map(|t| format!("{} — {}", t.title, t.artist));
            let tray_state = (playing && track.is_some(), label);
            if self.last_tray_state.as_ref() != Some(&tray_state) {
                self.last_tray_state = Some(tray_state.clone());
                let _ = tray.update_tx.send(tray_state);
            }
        }

        while let Ok((done_key, result)) = self.cover_rx.try_recv() {
            if self.cover_track.as_ref() == Some(&done_key) {
                if let Some((path, url)) = result {
                    self.cover_file = Some(path);
                    self.cover_url = Some(url);
                    self.cover_dirty = true;
                }
            } else if let Some((path, _)) = result {
                let _ = std::fs::remove_file(path);
            }
        }

        let Some(c) = &mut self.controls else {
            return;
        };
        let track = track.filter(|_| enabled);
        let key = track.map(|t| t.path.to_string_lossy().into_owned());
        let duration = if duration.is_finite() {
            duration.max(0.0)
        } else {
            0.0
        };
        let duration_key = (duration * 1000.0) as u64;

        if self.cover_track != key {
            self.cover_track = key.clone();
            self.cover_url = None;
            self.artwork_failed = false;
            self.cover_dirty = false;
            if let Some(path) = self.cover_file.take() {
                let _ = std::fs::remove_file(path);
            }
            if let (Some(t), Some(job_key)) = (track, key.clone()) {
                let tx = self.cover_tx.clone();
                let path = t.path.clone();
                let repaint = self.repaint.clone();
                std::thread::spawn(move || {
                    let result = media_cover(&path);
                    let _ = tx.send((job_key, result));
                    request_repaint(&repaint);
                });
            }
            self.last_duration = None;
        }

        if self.last_track != key || self.last_duration != Some(duration_key) || self.cover_dirty {
            self.cover_dirty = false;
            let metadata = |cover_url| match track {
                Some(t) => MediaMetadata {
                    title: Some(&t.title),
                    artist: Some(&t.artist),
                    album: Some(&t.album),
                    duration: Some(Duration::from_secs_f32(duration)),
                    cover_url,
                },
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
                                    self.media_error =
                                        Some(format!("Metadata recovery failed: {e:?}"));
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
                    if self.media_error.as_deref() != Some(&message) {
                        eprintln!("Pulse SMTC/MPRIS: {message}");
                    }
                    self.media_error = Some(message);
                }
            }
        }

        let state = (
            track.is_some(),
            playing && track.is_some(),
            position.max(0.) as u64,
        );
        if self.last_state != Some(state) {
            let progress = Some(MediaPosition(Duration::from_secs(state.2)));
            match c.set_playback(if !state.0 {
                MediaPlayback::Stopped
            } else if state.1 {
                MediaPlayback::Playing { progress }
            } else {
                MediaPlayback::Paused { progress }
            }) {
                Ok(()) => self.last_state = Some(state),
                Err(e) => {
                    self.media_error = Some(format!("Playback state update failed: {e:?}"))
                }
            }
        }

        #[cfg(not(windows))]
        {
            let vol = volume.clamp(0.0, 1.0);
            let vol_key = (vol * 100.0).round() as u32;
            if self.last_volume != Some(vol_key) && c.set_volume(vol as f64).is_ok() {
                self.last_volume = Some(vol_key);
            }
        }
        #[cfg(windows)]
        let _ = volume;
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        if let Some(mut c) = self.controls.take() {
            let _ = c.set_playback(MediaPlayback::Stopped);
            let _ = c.set_metadata(MediaMetadata::default());
            let _ = c.detach();
        }
        #[cfg(target_os = "linux")]
        if let Some(tray) = self.tray.take() {
            drop(tray.update_tx);
            tray.handle.shutdown().wait();
        }
        if let Some(path) = self.cover_file.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn media_cover(track: &std::path::Path) -> Option<(PathBuf, String)> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let image = crate::library::cover(track)?;
    let dir = dirs::cache_dir()?.join("pulse-player").join("media-art");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!(
        "{}-{}.png",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    image.save(&path).ok()?;
    let absolute = path.to_str()?.replace('\\', "/");
    let mut url = if absolute.starts_with('/') {
        String::from("file://")
    } else {
        String::from("file:///")
    };
    for b in absolute.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/:".contains(&b) {
            url.push(b as char);
        } else {
            url.push_str(&format!("%{b:02X}"));
        }
    }
    Some((path, url))
}

#[cfg(windows)]
pub fn register_app_identity() {
    use std::os::windows::process::CommandExt;
    #[link(name = "shell32")]
    extern "system" {
        fn SetCurrentProcessExplicitAppUserModelID(id: *const u16) -> i32;
    }
    const ID: &str = "PulseMusic.Player";
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let icon = format!("{},0", exe.display());
    let key = format!(r"HKCU\Software\Classes\AppUserModelId\{ID}");
    for (name, value) in [("DisplayName", "Pulse Music"), ("IconUri", icon.as_str())] {
        let result = std::process::Command::new("reg.exe")
            .args(["add", &key, "/v", name, "/t", "REG_SZ", "/d", value, "/f"])
            .creation_flags(0x08000000)
            .output();
        if !matches!(result, Ok(ref output) if output.status.success()) {
            eprintln!("Pulse: application identity registration failed for {name}");
            return;
        }
    }
    let id: Vec<u16> = ID.encode_utf16().chain(std::iter::once(0)).collect();
    let result = unsafe { SetCurrentProcessExplicitAppUserModelID(id.as_ptr()) };
    if let Err(e) = windows_media::register_shortcut(&exe, ID) {
        eprintln!("Pulse Start menu registration: {e:?}");
    }
    if result < 0 {
        eprintln!("Pulse: application identity HRESULT {result:#x}");
    }
}
#[cfg(not(windows))]
pub fn register_app_identity() {}
