#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod audio;
mod desktop;
mod discord;
mod equalizer;
mod library;
mod updates;

use audio::Audio;
use eframe::egui::{self, Color32, RichText, TextureHandle, Vec2};
use library::Track;
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    future::Future,
    path::PathBuf,
    pin::Pin,
    rc::Rc,
    sync::{
        mpsc::{self, Receiver, Sender, TryRecvError},
        Arc,
    },
    task::{Context, Poll, Wake, Waker},
    time::{Duration, Instant},
};

const MUTED: Color32 = Color32::from_rgb(202, 196, 208);
const SURFACE: Color32 = Color32::from_rgb(20, 18, 24);
const CONTAINER: Color32 = Color32::from_rgb(33, 31, 38);
const HIGH: Color32 = Color32::from_rgb(43, 41, 48);

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
enum Accent {
    Custom([u8; 3]),
    #[default]
    Lavender,
    Blue,
    Teal,
    Green,
    Rose,
    Amber,
    Red,
    Slate,
    Monochrome,
}

impl Accent {
    const ALL: [Self; 9] = [
        Self::Lavender,
        Self::Blue,
        Self::Teal,
        Self::Green,
        Self::Rose,
        Self::Amber,
        Self::Red,
        Self::Slate,
        Self::Monochrome,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Custom(_) => "Artwork",
            Self::Lavender => "Lavender",
            Self::Blue => "Blue",
            Self::Teal => "Teal",
            Self::Green => "Green",
            Self::Rose => "Rose",
            Self::Amber => "Amber",
            Self::Red => "Red",
            Self::Slate => "Slate",
            Self::Monochrome => "Monochrome",
        }
    }

    fn color(self) -> Color32 {
        let (r, g, b) = match self {
            Self::Custom([r, g, b]) => (r, g, b),
            Self::Lavender => (208, 188, 255),
            Self::Blue => (168, 199, 250),
            Self::Teal => (128, 213, 200),
            Self::Green => (181, 217, 156),
            Self::Rose => (255, 177, 200),
            Self::Amber => (244, 192, 120),
            Self::Red => (255, 180, 171),
            Self::Slate => (188, 199, 220),
            Self::Monochrome => (212, 212, 212),
        };
        Color32::from_rgb(r, g, b)
    }

    fn primary(self, light: bool) -> Color32 {
        let c = self.color();
        if !light {
            return c;
        }
        // Darken pastel M3 accents in light mode so foreground text and icons stay legible.
        Color32::from_rgb(
            (u16::from(c.r()) * 46 / 100) as u8,
            (u16::from(c.g()) * 46 / 100) as u8,
            (u16::from(c.b()) * 46 / 100) as u8,
        )
    }

    fn container(self, light: bool) -> Color32 {
        let c = self.color();
        if !light {
            Color32::from_rgb(c.r() / 4 + 22, c.g() / 4 + 22, c.b() / 4 + 22)
        } else {
            Color32::from_rgb(
                ((244u16 * 3 + u16::from(c.r())) / 4) as u8,
                ((244u16 * 3 + u16::from(c.g())) / 4) as u8,
                ((244u16 * 3 + u16::from(c.b())) / 4) as u8,
            )
        }
    }

    fn on_primary(self, light: bool) -> Color32 {
        if light {
            Color32::WHITE
        } else {
            let c = self.color();
            Color32::from_rgb(c.r() / 6, c.g() / 6, c.b() / 6)
        }
    }

    fn on_container(self, light: bool) -> Color32 {
        self.primary(light)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
enum Sort {
    Number,
    Title,
    #[default]
    Artist,
    Album,
    Duration,
    ImportOrder,
}

impl Sort {
    const ALL: [Self; 6] = [
        Self::Number,
        Self::Title,
        Self::Artist,
        Self::Album,
        Self::Duration,
        Self::ImportOrder,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Number => "Track number",
            Self::Title => "Title",
            Self::Artist => "Artist",
            Self::Album => "Album",
            Self::Duration => "Duration",
            Self::ImportOrder => "Import order",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
enum Repeat {
    #[default]
    Off,
    All,
    One,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

impl Theme {
    fn light(self, ctx: &egui::Context) -> bool {
        match self {
            Self::Dark => false,
            Self::Light => true,
            Self::System => ctx.input(|i| i.raw.system_theme == Some(egui::Theme::Light)),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Playlist {
    name: String,
    tracks: Vec<PathBuf>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Listening {
    plays: u64,
    seconds: f64,
    last_played: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    online_artwork: bool,
    discord_enabled: bool,
    crossfade: bool,
    crossfade_seconds: f32,
    equalizer: equalizer::Config,
    listening: HashMap<PathBuf, Listening>,
    auto_check_updates: bool,
    media_controls: bool,
    close_to_tray: bool,
    minimise_to_tray: bool,
    auto_resume: bool,
    theme: Theme,
    restore_playback: bool,
    last_track: Option<PathBuf>,
    last_position: f32,
    saved_queue: VecDeque<PathBuf>,
    mini_on_top: bool,
    playlists: Vec<Playlist>,
    favourites: HashSet<PathBuf>,
    dynamic_accent: bool,
    tracks: Vec<Track>,
    volume: f32,
    shuffle: bool,
    repeat: Repeat,
    accent: Accent,
    sort: Sort,
    descending: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            online_artwork: false,
            discord_enabled: false,
            crossfade: false,
            crossfade_seconds: 8.0,
            equalizer: equalizer::Config::default(),
            listening: HashMap::new(),
            auto_check_updates: true,
            media_controls: true,
            close_to_tray: false,
            minimise_to_tray: false,
            auto_resume: false,
            theme: Theme::Dark,
            restore_playback: true,
            last_track: None,
            last_position: 0.0,
            saved_queue: VecDeque::new(),
            mini_on_top: false,
            playlists: Vec::new(),
            favourites: HashSet::new(),
            dynamic_accent: false,
            tracks: Vec::new(),
            volume: 0.65,
            shuffle: false,
            repeat: Repeat::Off,
            accent: Accent::default(),
            sort: Sort::default(),
            descending: false,
        }
    }
}

fn config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Pulse")
        .join("library.json")
}

fn stamp(seconds: f32) -> String {
    let s = if seconds.is_finite() {
        seconds.max(0.0) as u64
    } else {
        0
    };
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn block_on<F: Future>(fut: F) -> F::Output {
    struct ThreadWaker(std::thread::Thread);
    impl Wake for ThreadWaker {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(ThreadWaker(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut fut = std::pin::pin!(fut);
    loop {
        match Pin::as_mut(&mut fut).poll(&mut cx) {
            Poll::Ready(out) => return out,
            Poll::Pending => std::thread::park(),
        }
    }
}

fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let raw = uri.strip_prefix("file://")?;
    let path_part = if let Some(rest) = raw.strip_prefix("localhost/") {
        format!("/{rest}")
    } else {
        raw.to_owned()
    };
    let bytes = path_part.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    decoded.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    let s = String::from_utf8(decoded).ok()?;
    #[cfg(windows)]
    let s = s.strip_prefix('/').unwrap_or(&s).replace('/', "\\");
    Some(PathBuf::from(s))
}

fn parse_cli_path(arg: &std::ffi::OsStr) -> Option<PathBuf> {
    if let Some(s) = arg.to_str() {
        if s.starts_with("file://") {
            return uri_to_path(s).filter(|p| p.exists());
        }
    }
    let path = PathBuf::from(arg);
    path.exists().then_some(path)
}

type MetadataBatch = Vec<(usize, PathBuf, Option<u32>)>;
#[derive(PartialEq, Clone, Copy)]
enum Page {
    Songs,
    Artists,
    Albums,
    Settings,
    Favourites,
    Playlists,
    Queue,
    Recent,
    MostPlayed,
    Added,
    Statistics,
}

struct PulseCore {
    discord: discord::Presence,
    listen_tick: Instant,
    session_seconds: f64,
    session_counted: bool,
    stats_pending: bool,
    reset_stats: bool,
    updates: updates::State,
    desktop: Option<desktop::Desktop>,
    hidden: bool,
    quitting: bool,
    mini: bool,
    normal_size: Vec2,
    last_checkpoint: Instant,
    queue: VecDeque<PathBuf>,
    playlist: Option<usize>,
    playlist_name: String,
    confirm_delete_playlist: Option<usize>,
    artwork_accent: Option<Accent>,
    cover_image: Option<Arc<image::RgbaImage>>,
    cover_dirty: bool,
    cover_online_loaded: bool,
    cover_tx: Sender<(PathBuf, Option<image::RgbaImage>)>,
    cover_rx: Receiver<(PathBuf, Option<image::RgbaImage>)>,
    dialog_rx: Option<Receiver<Vec<PathBuf>>>,
    settings: Settings,
    pre_mute_volume: f32,
    audio: Audio,
    current: Option<usize>,
    selected: Option<usize>,
    search: String,
    focus_search: bool,
    page: Page,
    group: Option<String>,
    metadata: Option<Receiver<MetadataBatch>>,
    scan: Option<Receiver<Vec<Track>>>,
    pending: Vec<PathBuf>,
    known: HashSet<PathBuf>,
    status: String,
    history: Vec<usize>,
    seek_preview: Option<f32>,
    dirty: bool,
}

impl PulseCore {
    fn new() -> Self {
        let mut settings: Settings = std::fs::read(config_path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        settings.volume = if settings.volume.is_finite() {
            settings.volume.clamp(0.0, 1.0)
        } else {
            0.65
        };
        settings.equalizer.sanitize();
        settings.crossfade_seconds = if settings.crossfade_seconds.is_finite() {
            settings.crossfade_seconds.clamp(1.0, 12.0)
        } else {
            8.0
        };
        let pre_mute_volume = if settings.volume > 0.01 {
            settings.volume
        } else {
            0.65
        };
        let known = settings.tracks.iter().map(|t| t.path.clone()).collect();
        let (cover_tx, cover_rx) = mpsc::channel();
        let mut core = Self {
            discord: discord::Presence::default(),
            listen_tick: Instant::now(),
            session_seconds: 0.0,
            session_counted: false,
            stats_pending: false,
            reset_stats: false,
            updates: updates::State::default(),
            desktop: None,
            hidden: false,
            quitting: false,
            mini: false,
            normal_size: Vec2::new(1280.0, 820.0),
            last_checkpoint: Instant::now(),
            queue: VecDeque::new(),
            playlist: None,
            playlist_name: String::new(),
            confirm_delete_playlist: None,
            artwork_accent: None,
            cover_image: None,
            cover_dirty: false,
            cover_online_loaded: false,
            cover_tx,
            cover_rx,
            dialog_rx: None,
            settings,
            pre_mute_volume,
            audio: Audio::new(),
            current: None,
            selected: None,
            search: String::new(),
            focus_search: false,
            page: Page::Songs,
            group: None,
            metadata: None,
            scan: None,
            pending: Vec::new(),
            known,
            status: String::new(),
            history: Vec::new(),
            seek_preview: None,
            dirty: false,
        };
        core.audio.equalizer.set(core.settings.equalizer);
        let missing: Vec<_> = core
            .settings
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| !t.number_checked)
            .map(|(i, t)| (i, t.path.clone()))
            .collect();
        if !missing.is_empty() {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                for chunk in missing.chunks(64) {
                    let batch = chunk
                        .iter()
                        .map(|(i, path)| (*i, path.clone(), Track::read(path.clone()).number))
                        .collect();
                    if tx.send(batch).is_err() {
                        break;
                    }
                }
            });
            core.metadata = Some(rx);
        }
        if core.settings.restore_playback {
            core.queue = core.settings.saved_queue.clone();
            if let Some(i) = core
                .settings
                .last_track
                .as_ref()
                .and_then(|p| core.settings.tracks.iter().position(|t| &t.path == p))
            {
                let position = core.settings.last_position;
                core.play(i, false);
                if core.audio.loaded() {
                    if !core.settings.auto_resume {
                        core.audio.pause();
                    }
                    if position.is_finite() && position > 0.0 && position < core.audio.duration {
                        if let Err(e) = core.audio.seek(position) {
                            core.status = format!("Restore seek failed: {e}");
                        }
                    }
                }
            }
        }
        let cli_paths: Vec<PathBuf> = std::env::args_os()
            .skip(1)
            .filter_map(|arg| parse_cli_path(&arg))
            .collect();
        core.enqueue(cli_paths);
        core
    }

    // Sample elapsed playback time, not the seekable media position.
    fn sample_listening(&mut self) {
        let elapsed = self.listen_tick.elapsed().as_secs_f64();
        self.listen_tick = Instant::now();
        if !self.audio.playing() || elapsed > 2.0 {
            return;
        }
        let Some(track) = self.current.and_then(|i| self.settings.tracks.get(i)) else {
            return;
        };
        let entry = self.settings.listening.entry(track.path.clone()).or_default();
        entry.seconds += elapsed;
        self.session_seconds += elapsed;
        let threshold = if self.audio.duration > 0.0 {
            (self.audio.duration as f64 / 2.0).clamp(1.0, 30.0)
        } else {
            30.0
        };
        if !self.session_counted && self.session_seconds >= threshold {
            entry.plays = entry.plays.saturating_add(1);
            entry.last_played = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            self.session_counted = true;
        }
        self.stats_pending = true;
        if self.session_counted && entry.plays > 0 && self.session_seconds - elapsed < threshold {
            self.dirty = true;
        }
    }

    fn save(&mut self) {
        if self.stats_pending {
            self.dirty = true;
            self.stats_pending = false;
        }
        if self.settings.restore_playback {
            let track = self
                .current
                .and_then(|i| self.settings.tracks.get(i))
                .map(|t| t.path.clone());
            let position = if self.audio.loaded() {
                self.audio.position()
            } else {
                0.0
            };
            if self.settings.last_track != track
                || self.settings.last_position != position
                || self.settings.saved_queue != self.queue
            {
                self.settings.last_track = track;
                self.settings.last_position = position;
                self.settings.saved_queue = self.queue.clone();
                self.dirty = true;
            }
        } else if self.settings.last_track.is_some()
            || !self.settings.saved_queue.is_empty()
            || self.settings.last_position != 0.0
        {
            self.settings.last_track = None;
            self.settings.last_position = 0.0;
            self.settings.saved_queue.clear();
            self.dirty = true;
        }
        if !self.dirty {
            return;
        }
        let path = config_path();
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let bytes = serde_json::to_vec_pretty(&self.settings)?;
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, &bytes).is_ok() {
                if std::fs::rename(&tmp, &path).is_err() {
                    let _ = std::fs::remove_file(&tmp);
                    std::fs::write(&path, &bytes)?;
                }
            } else {
                std::fs::write(&path, &bytes)?;
            }
            Ok(())
        })();
        match result {
            Ok(()) => self.dirty = false,
            Err(e) => self.status = format!("Could not save library: {e}"),
        }
    }

    fn enqueue(&mut self, paths: Vec<PathBuf>) {
        self.pending.extend(paths);
        if self.scan.is_none() && !self.pending.is_empty() {
            let (tx, rx) = mpsc::channel();
            library::scan(std::mem::take(&mut self.pending), tx);
            self.scan = Some(rx);
            self.status = "Importing music...".into();
        }
    }

    fn poll_scan(&mut self) {
        let mut finished = false;
        if let Some(rx) = &self.scan {
            for _ in 0..8 {
                match rx.try_recv() {
                    Ok(batch) => {
                        for track in batch {
                            if self.known.insert(track.path.clone()) {
                                self.settings.tracks.push(track);
                                self.dirty = true;
                            }
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        finished = true;
                        break;
                    }
                }
            }
        }
        if finished {
            self.scan = None;
            self.status = format!("{} tracks in your library", self.settings.tracks.len());
            self.save();
            self.enqueue(Vec::new());
        }
    }

    fn play(&mut self, index: usize, remember: bool) {
        self.play_transition(index, remember, 0.0);
    }

    fn play_transition(&mut self, index: usize, remember: bool, fade: f32) {
        let Some(track) = self.settings.tracks.get(index) else {
            return;
        };
        match self
            .audio
            .load_transition(&track.path, self.settings.volume, track.seconds, fade)
        {
            Ok(()) => {
                if remember {
                    if let Some(old) = self.current {
                        if old != index {
                            if self.history.len() >= 200 {
                                self.history.remove(0);
                            }
                            self.history.push(old);
                        }
                    }
                }
                self.session_seconds = 0.0;
                self.session_counted = false;
                self.current = Some(index);
                self.selected = Some(index);
                self.seek_preview = None;
                let artwork = library::cover(&track.path).map(Arc::new);
                self.artwork_accent = artwork.as_deref().and_then(artwork_color);
                self.cover_image = artwork;
                self.cover_dirty = true;
                self.cover_online_loaded = false;
                self.listen_tick = Instant::now();
                self.status.clear();
            }
            Err(e) => self.status = format!("Cannot play {}: {e}", track.title),
        }
    }

    fn effective_accent(&self) -> Accent {
        if self.settings.dynamic_accent {
            self.artwork_accent.unwrap_or(self.settings.accent)
        } else {
            self.settings.accent
        }
    }

    fn favourite(&mut self, path: PathBuf) {
        if !self.settings.favourites.remove(&path) {
            self.settings.favourites.insert(path);
        }
        self.dirty = true;
    }

    fn remove_track(&mut self, index: usize) {
        let path = self.settings.tracks[index].path.clone();
        self.settings.tracks.remove(index);
        self.known.remove(&path);
        self.settings.listening.remove(&path);
        self.settings.favourites.remove(&path);
        self.queue.retain(|p| p != &path);
        for list in &mut self.settings.playlists {
            list.tracks.retain(|p| p != &path);
        }
        let adjust = |i: usize| {
            if i == index {
                None
            } else {
                Some(if i > index { i - 1 } else { i })
            }
        };
        if self.current == Some(index) {
            self.audio.stop();
            self.cover_image = None;
            self.cover_dirty = true;
            self.cover_online_loaded = false;
            self.artwork_accent = None;
        }
        self.current = self.current.and_then(adjust);
        self.selected = self.selected.and_then(adjust);
        self.history = self.history.iter().copied().filter_map(adjust).collect();
        self.dirty = true;
    }

    fn ordered_indices(&self) -> Vec<usize> {
        let mut indices: Vec<usize> = (0..self.settings.tracks.len()).collect();
        let sort = self.settings.sort;
        indices.sort_by_cached_key(|&i| {
            let t = &self.settings.tracks[i];
            let artist = t.artist.to_lowercase();
            let album = t.album.to_lowercase();
            let title = t.title.to_lowercase();
            match sort {
                Sort::Number => (
                    String::new(),
                    String::new(),
                    t.number.unwrap_or(u32::MAX) as u64,
                    artist,
                    album,
                    title,
                    i,
                ),
                Sort::Title => (title, artist, 0, album, String::new(), String::new(), i),
                Sort::Artist => (artist, album, 0, title, String::new(), String::new(), i),
                Sort::Album => (album, artist, 0, title, String::new(), String::new(), i),
                Sort::Duration => (
                    String::new(),
                    String::new(),
                    (t.seconds.max(0.0) * 1000.0) as u64,
                    artist,
                    album,
                    title,
                    i,
                ),
                Sort::ImportOrder => (
                    String::new(),
                    String::new(),
                    i as u64,
                    String::new(),
                    String::new(),
                    String::new(),
                    i,
                ),
            }
        });
        if self.settings.descending {
            indices.reverse();
        }
        if sort == Sort::Number {
            indices.sort_by_key(|&i| self.settings.tracks[i].number.is_none());
        }
        indices
    }

    fn next(&mut self, automatic: bool) {
        self.next_transition(automatic, 0.0);
    }

    fn next_transition(&mut self, automatic: bool, fade: f32) {
        let n = self.settings.tracks.len();
        if n == 0 {
            return;
        }
        if !(automatic && self.settings.repeat == Repeat::One && self.current.is_some()) {
            while let Some(path) = self.queue.pop_front() {
                if let Some(i) = self.settings.tracks.iter().position(|t| t.path == path) {
                    if automatic && fade == 0.0 {
                        self.audio.stop();
                    }
                    self.play_transition(i, true, fade);
                    return;
                }
            }
        }
        let order = self.ordered_indices();
        let next = match self.current {
            None => order.first().copied(),
            Some(i) if automatic && self.settings.repeat == Repeat::One => Some(i),
            Some(i) if self.settings.shuffle && n > 1 => {
                let r = rand::random_range(0..n - 1);
                Some(if r >= i { r + 1 } else { r })
            }
            Some(i) => {
                let pos = order.iter().position(|&j| j == i).unwrap_or(0);
                order.get(pos + 1).copied().or_else(|| {
                    if !automatic || self.settings.repeat == Repeat::All {
                        order.first().copied()
                    } else {
                        None
                    }
                })
            }
        };
        if automatic && fade == 0.0 {
            self.audio.stop();
        }
        if let Some(i) = next {
            self.play_transition(i, true, fade);
        }
    }

    fn previous(&mut self) {
        if self.audio.position() > 3.0 {
            if let Err(e) = self.audio.seek(0.0) {
                self.status = e;
            }
            return;
        }
        if let Some(i) = self.history.pop().or_else(|| {
            self.current.and_then(|i| {
                let order = self.ordered_indices();
                let pos = order.iter().position(|&j| j == i)?;
                order.get(pos.saturating_sub(1)).copied()
            })
        }) {
            self.play(i, false);
        }
    }

    fn toggle(&mut self) {
        if self.audio.playing() || (self.audio.loaded() && !self.audio.ended()) {
            self.audio.toggle();
        } else if let Some(i) = self.current.or(self.selected) {
            self.play(i, false);
        } else {
            self.next(false);
        }
    }

    fn set_volume(&mut self, volume: f32) {
        let v = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            self.settings.volume
        };
        if v > 0.01 {
            self.pre_mute_volume = v;
        }
        self.settings.volume = v;
        self.audio.volume(v);
        self.dirty = true;
    }

    fn toggle_mute(&mut self) {
        if self.settings.volume > 0.0 {
            self.pre_mute_volume = self.settings.volume;
            self.settings.volume = 0.0;
        } else {
            self.settings.volume = if self.pre_mute_volume > 0.01 {
                self.pre_mute_volume
            } else {
                0.65
            };
        }
        self.audio.volume(self.settings.volume);
        self.dirty = true;
    }

    fn clear(&mut self) {
        self.metadata = None;
        self.audio.stop();
        self.current = None;
        self.selected = None;
        self.cover_image = None;
        self.cover_dirty = true;
        self.cover_online_loaded = false;
        self.history.clear();
        self.settings.tracks.clear();
        self.settings.listening.clear();
        self.settings.favourites.clear();
        for p in &mut self.settings.playlists {
            p.tracks.clear();
        }
        self.playlist = None;
        self.playlist_name.clear();
        self.confirm_delete_playlist = None;
        self.queue.clear();
        self.artwork_accent = None;
        self.known.clear();
        self.dirty = true;
        self.save();
        self.status = "Library cleared. Your files have not been deleted.".into();
    }

    fn open_uri(&mut self, uri: &str) {
        let Some(path) = uri_to_path(uri) else {
            return;
        };
        if !path.exists() {
            return;
        }
        let canonical = path.canonicalize().unwrap_or(path);
        if let Some(i) = self
            .settings
            .tracks
            .iter()
            .position(|t| t.path == canonical)
        {
            self.play(i, true);
        } else if library::supported(&canonical) {
            let track = Track::read(canonical.clone());
            if self.known.insert(canonical) {
                self.settings.tracks.push(track);
                self.dirty = true;
                self.play(self.settings.tracks.len() - 1, true);
            }
        } else if canonical.is_dir() {
            self.enqueue(vec![canonical]);
        }
    }

    /// Runs non-UI background logic and returns `true` if a `Show` command was handled.
    fn tick_common(&mut self, ctx: Option<&egui::Context>) -> bool {
        if self.settings.online_artwork && self.cover_image.is_none() && !self.cover_online_loaded
        {
            if let Some(track) = self.current.and_then(|i| self.settings.tracks.get(i)) {
                if let Some(found) = discord::player_cover(track) {
                    self.artwork_accent = artwork_color(&found.image);
                    self.cover_image = Some(found.image);
                    self.cover_dirty = true;
                    self.cover_online_loaded = true;
                    if let Some(ctx) = ctx {
                        ctx.request_repaint();
                    }
                }
            }
        }

        self.sample_listening();
        self.updates.poll();
        self.discord.publish(
            self.settings.discord_enabled,
            self.current.and_then(|i| self.settings.tracks.get(i)),
            self.audio.playing(),
            self.audio.position(),
            self.audio.duration,
        );

        let commands = self
            .desktop
            .as_ref()
            .map(|d| d.commands())
            .unwrap_or_default();
        let mut restoring = false;
        for command in commands {
            use desktop::Command::*;
            let mapped = match command {
                Media(c) => {
                    if !self.settings.media_controls {
                        continue;
                    }
                    match c {
                        desktop::MediaCommand::Toggle => Toggle,
                        desktop::MediaCommand::Play => Play,
                        desktop::MediaCommand::Pause => Pause,
                        desktop::MediaCommand::Next => Next,
                        desktop::MediaCommand::Previous => Previous,
                        desktop::MediaCommand::Stop => Stop,
                        desktop::MediaCommand::Seek(p) => Seek(p),
                        desktop::MediaCommand::SeekBy(delta) => {
                            let target = (self.audio.position() + delta)
                                .clamp(0.0, self.audio.duration.max(0.0));
                            Seek(target)
                        }
                        desktop::MediaCommand::SetVolume(v) => {
                            self.set_volume(v);
                            continue;
                        }
                        desktop::MediaCommand::Raise => Show,
                        desktop::MediaCommand::Quit => Quit,
                    }
                }
                other => other,
            };
            match mapped {
                Media(_) => unreachable!(),
                OpenUri(uri) => self.open_uri(&uri),
                Show => {
                    restoring = true;
                    self.hidden = false;
                    if let Some(ctx) = ctx {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                }
                Quit => {
                    self.quitting = true;
                    self.save();
                    if let Some(ctx) = ctx {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    return restoring;
                }
                Toggle => self.toggle(),
                Play => {
                    if !self.audio.playing() {
                        self.toggle();
                    }
                }
                Pause => self.audio.pause(),
                Next => self.next(false),
                Previous => self.previous(),
                Stop => {
                    self.audio.pause();
                    let _ = self.audio.seek(0.0);
                }
                Seek(p) => {
                    if p.is_finite() {
                        let _ = self.audio.seek(p.clamp(0.0, self.audio.duration.max(0.0)));
                    }
                }
            }
        }

        if let Some(rx) = &self.dialog_rx {
            match rx.try_recv() {
                Ok(paths) => {
                    self.dialog_rx = None;
                    if !paths.is_empty() {
                        self.enqueue(paths);
                    }
                }
                Err(TryRecvError::Disconnected) => self.dialog_rx = None,
                Err(TryRecvError::Empty) => {}
            }
        }

        self.poll_scan();
        if let Some(rx) = &self.metadata {
            match rx.try_recv() {
                Ok(batch) => {
                    for (i, path, number) in batch {
                        if let Some(t) = self.settings.tracks.get_mut(i) {
                            if t.path == path {
                                t.number = number;
                                t.number_checked = true;
                                self.dirty = true;
                            }
                        }
                    }
                }
                Err(TryRecvError::Disconnected) => self.metadata = None,
                Err(TryRecvError::Empty) => {}
            }
        }

        self.audio.tick_fade();
        if self.audio.ended() {
            self.next(true);
        } else if self.settings.crossfade && self.settings.repeat != Repeat::One {
            if let Some(fade) = self.audio.fade_due(self.settings.crossfade_seconds) {
                self.next_transition(true, fade);
            }
        }

        if let Some(d) = &mut self.desktop {
            let active_track = self
                .current
                .filter(|_| self.audio.loaded())
                .and_then(|i| self.settings.tracks.get(i));
            d.publish(
                active_track,
                self.audio.playing(),
                self.audio.position(),
                self.audio.duration,
                self.settings.volume,
                self.settings.media_controls,
            );
        }

        if self.last_checkpoint.elapsed() >= Duration::from_secs(15) {
            self.save();
            self.last_checkpoint = Instant::now();
        }
        restoring
    }

    fn tick_background(&mut self) {
        self.tick_common(None);
    }
}

struct PulseView {
    core: Rc<RefCell<PulseCore>>,
    attached: bool,
    cover: Option<TextureHandle>,
    album_covers: HashMap<PathBuf, Option<TextureHandle>>,
    cover_jobs: HashSet<PathBuf>,
}

impl PulseView {
    fn new(cc: &eframe::CreationContext<'_>, core: Rc<RefCell<PulseCore>>) -> Self {
        {
            let mut c = core.borrow_mut();
            let accent = c.effective_accent();
            let light = c.settings.theme.light(&cc.egui_ctx);
            Self::apply_style(&cc.egui_ctx, accent, light);
            if c.settings.auto_check_updates
                && matches!(c.updates, updates::State::Idle)
            {
                c.updates.start(&cc.egui_ctx);
            }
            c.cover_dirty = c.cover_image.is_some();
        }
        Self {
            core,
            attached: false,
            cover: None,
            album_covers: HashMap::new(),
            cover_jobs: HashSet::new(),
        }
    }

    fn apply_style(ctx: &egui::Context, accent: Accent, light: bool) {
        let mut style = (*ctx.style()).clone();
        style.visuals = if light {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        };
        style.visuals.panel_fill = if light {
            Color32::from_rgb(255, 251, 255)
        } else {
            SURFACE
        };
        style.visuals.window_fill = if light {
            Color32::from_rgb(243, 237, 247)
        } else {
            CONTAINER
        };
        style.visuals.extreme_bg_color = if light {
            Color32::from_rgb(232, 225, 235)
        } else {
            HIGH
        };
        style.visuals.faint_bg_color = style.visuals.window_fill;
        style.visuals.widgets.inactive.bg_fill = style.visuals.extreme_bg_color;
        style.visuals.widgets.hovered.bg_fill = accent.container(light);
        style.visuals.widgets.active.bg_fill = accent.container(light);
        style.visuals.selection.bg_fill = accent.container(light);
        style.visuals.selection.stroke.color = accent.primary(light);
        style.visuals.override_text_color = Some(if light {
            Color32::from_rgb(29, 27, 32)
        } else {
            Color32::from_rgb(230, 225, 229)
        });
        style.visuals.widgets.active.fg_stroke.color = accent.primary(light);
        style.visuals.widgets.hovered.fg_stroke.color = accent.primary(light);
        style.visuals.widgets.inactive.fg_stroke.color = if light {
            Color32::from_rgb(73, 69, 79)
        } else {
            MUTED
        };
        for w in [
            &mut style.visuals.widgets.noninteractive,
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
            &mut style.visuals.widgets.open,
        ] {
            w.corner_radius = egui::CornerRadius::same(16);
            w.bg_stroke = egui::Stroke::NONE;
        }
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(14.0, 8.0);
        ctx.set_style(style);
    }

    fn sync_cover_texture(&mut self, ctx: &egui::Context) {
        let mut c = self.core.borrow_mut();
        if c.cover_dirty {
            c.cover_dirty = false;
            self.cover = c.cover_image.as_ref().map(|img| {
                let color = egui::ColorImage::from_rgba_unmultiplied(
                    [img.width() as usize, img.height() as usize],
                    img.as_raw(),
                );
                ctx.load_texture("album-cover", color, egui::TextureOptions::LINEAR)
            });
        }
        while let Ok((path, image)) = c.cover_rx.try_recv() {
            self.cover_jobs.remove(&path);
            let texture = image.map(|img| {
                ctx.load_texture(
                    format!("album-grid:{}", path.display()),
                    egui::ColorImage::from_rgba_unmultiplied(
                        [img.width() as usize, img.height() as usize],
                        img.as_raw(),
                    ),
                    egui::TextureOptions::LINEAR,
                )
            });
            self.album_covers.insert(path, texture);
        }
    }

    fn set_mini(&mut self, ctx: &egui::Context, mini: bool) {
        let mut c = self.core.borrow_mut();
        if mini {
            c.normal_size = ctx
                .input(|i| {
                    i.viewport()
                        .inner_rect
                        .map(|r| r.size())
                        .unwrap_or_else(|| i.screen_rect().size())
                });
            if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(Vec2::new(360.0, 200.0)));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(420.0, 240.0)));
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(Vec2::new(850.0, 540.0)));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(c.normal_size));
        }
        c.mini = mini;
        Self::update_pin(&c, ctx);
    }

    fn update_pin(c: &PulseCore, ctx: &egui::Context) {
        let is_wayland = c.desktop.as_ref().is_some_and(|d| d.is_wayland());
        if is_wayland {
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
            if c.mini && c.settings.mini_on_top {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            },
        ));
    }

    fn start_folder_picker(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let mut c = self.core.borrow_mut();
        if c.dialog_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        c.dialog_rx = Some(rx);
        let fut = rfd::AsyncFileDialog::new()
            .set_title("Add music folder")
            .set_parent(frame)
            .pick_folder();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let paths = block_on(fut)
                .map(|h| vec![h.path().to_path_buf()])
                .unwrap_or_default();
            let _ = tx.send(paths);
            ctx.request_repaint();
        });
    }

    fn start_files_picker(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let mut c = self.core.borrow_mut();
        if c.dialog_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        c.dialog_rx = Some(rx);
        let fut = rfd::AsyncFileDialog::new()
            .set_title("Add music files")
            .add_filter(
                "Music",
                &["mp3", "flac", "wav", "ogg", "m4a", "aac", "mp4", "aiff", "aif"],
            )
            .set_parent(frame)
            .pick_files();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let paths = block_on(fut)
                .map(|handles| handles.into_iter().map(|h| h.path().to_path_buf()).collect())
                .unwrap_or_default();
            let _ = tx.send(paths);
            ctx.request_repaint();
        });
    }

    fn mini_ui(&mut self, ctx: &egui::Context, accent: Accent, light: bool, muted: Color32) {
        let is_wayland = self
            .core
            .borrow()
            .desktop
            .as_ref()
            .is_some_and(|d| d.is_wayland());
        let mut switch_full = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            let mut c = self.core.borrow_mut();
            ui.horizontal(|ui| {
                ui.heading("Pulse");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Full player").clicked() {
                        switch_full = true;
                    }
                    let pin = ui.add_enabled(
                        !is_wayland,
                        egui::Checkbox::new(&mut c.settings.mini_on_top, "Pin"),
                    );
                    if is_wayland {
                        pin.on_disabled_hover_text("Always-on-top is not supported on native Wayland");
                    } else if pin.changed() {
                        Self::update_pin(&c, ctx);
                        c.dirty = true;
                    }
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if let Some(cover) = &self.cover {
                    ui.add(
                        egui::Image::new((cover.id(), cover.size_vec2()))
                            .corner_radius(10.0)
                            .fit_to_exact_size(Vec2::splat(68.0)),
                    );
                } else {
                    let high = ui.visuals().extreme_bg_color;
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(68.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 10.0, high);
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "♪",
                        egui::FontId::proportional(26.0),
                        muted,
                    );
                }
                ui.vertical(|ui| {
                    if let Some(t) = c.current.and_then(|i| c.settings.tracks.get(i)) {
                        ui.add(egui::Label::new(RichText::new(&t.title).strong()).truncate());
                        ui.add(
                            egui::Label::new(RichText::new(&t.artist).small().color(muted))
                                .truncate(),
                        );
                    } else {
                        ui.label(RichText::new("No track selected").color(muted));
                    }
                    let display_pos = c.seek_preview.unwrap_or_else(|| c.audio.position());
                    ui.label(
                        RichText::new(format!(
                            "{} / {}",
                            stamp(display_pos),
                            stamp(c.audio.duration)
                        ))
                        .small()
                        .color(muted),
                    );
                });
            });
            ui.add_space(4.0);
            let total = c.audio.duration;
            let mut position = c
                .seek_preview
                .unwrap_or_else(|| c.audio.position())
                .clamp(0.0, total.max(0.0));
            ui.spacing_mut().slider_width = ui.available_width().max(120.0);
            let response = ui.add_enabled(
                total > 0.0,
                egui::Slider::new(&mut position, 0.0..=total.max(0.01))
                    .show_value(false)
                    .trailing_fill(true),
            );
            if response.changed() {
                c.seek_preview = Some(position);
            }
            if response.drag_stopped() || (response.changed() && !response.dragged()) {
                if let Err(e) = c.audio.seek(position) {
                    c.status = e;
                }
                c.seek_preview = None;
            }
            ui.horizontal(|ui| {
                if transport_icon(ui, accent, light, "previous", false)
                    .on_hover_text("Previous")
                    .clicked()
                {
                    c.previous();
                }
                let playing = c.audio.playing();
                if transport_icon(
                    ui,
                    accent,
                    light,
                    if playing { "pause" } else { "play" },
                    true,
                )
                .on_hover_text(if playing { "Pause" } else { "Play" })
                .clicked()
                {
                    c.toggle();
                }
                if transport_icon(ui, accent, light, "next", false)
                    .on_hover_text("Next")
                    .clicked()
                {
                    c.next(false);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{}%", (c.settings.volume * 100.0).round() as i32))
                            .small()
                            .color(muted),
                    );
                    ui.spacing_mut().slider_width = 84.0;
                    let mut vol = c.settings.volume;
                    if ui
                        .add(
                            egui::Slider::new(&mut vol, 0.0..=1.0)
                                .show_value(false)
                                .trailing_fill(true),
                        )
                        .on_hover_text("Volume")
                        .changed()
                    {
                        c.set_volume(vol);
                    }
                    let mute_label = if c.settings.volume == 0.0 {
                        "Muted"
                    } else {
                        "Vol"
                    };
                    if ui
                        .add(egui::Button::new(RichText::new(mute_label).small()).frame(false))
                        .on_hover_text("Mute / unmute (M)")
                        .clicked()
                    {
                        c.toggle_mute();
                    }
                });
            });
            if !c.status.is_empty() {
                ui.add(egui::Label::new(RichText::new(&c.status).small().color(muted)).truncate());
            }
        });
        if switch_full {
            self.set_mini(ctx, false);
        }
    }
}

impl eframe::App for PulseView {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if !self.attached {
            let mut c = self.core.borrow_mut();
            if let Some(d) = &mut c.desktop {
                d.attach_ui(ctx, frame);
            } else {
                c.desktop = Some(desktop::Desktop::new(ctx, frame));
            }
            self.attached = true;
        }

        let restoring = {
            let mut c = self.core.borrow_mut();
            let r = c.tick_common(Some(ctx));
            if c.quitting {
                return;
            }
            r
        };

        self.sync_cover_texture(ctx);

        {
            let mut c = self.core.borrow_mut();
            let tray = c.desktop.as_ref().is_some_and(|d| d.has_tray());
            let is_wayland = c.desktop.as_ref().is_some_and(|d| d.is_wayland());
            if tray && !c.quitting {
                let close = ctx.input(|i| i.viewport().close_requested());
                let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
                if is_wayland {
                    if close && c.settings.close_to_tray && !restoring {
                        // On Wayland, Visible(false) is a no-op; close the window cleanly and let
                        // the outer loop keep playback, MPRIS, Discord, and the tray alive.
                        c.hidden = true;
                        c.save();
                        if let Some(d) = &mut c.desktop {
                            d.detach_ui();
                        }
                        return;
                    }
                } else {
                    if close && c.settings.close_to_tray {
                        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    }
                    if !restoring
                        && ((close && c.settings.close_to_tray)
                            || (minimized && c.settings.minimise_to_tray && !c.hidden))
                    {
                        c.hidden = true;
                        c.save();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                    }
                }
            }
        }

        let (light, accent, is_wayland, tray) = {
            let c = self.core.borrow();
            (
                c.settings.theme.light(ctx),
                c.effective_accent(),
                c.desktop.as_ref().is_some_and(|d| d.is_wayland()),
                c.desktop.as_ref().is_some_and(|d| d.has_tray()),
            )
        };
        Self::apply_style(ctx, accent, light);
        let muted = if light {
            Color32::from_rgb(73, 69, 79)
        } else {
            MUTED
        };
        let high = ctx.style().visuals.extreme_bg_color;
        let container = ctx.style().visuals.window_fill;
        let primary = accent.primary(light);
        let on_primary = accent.on_primary(light);
        let selected_bg = accent.container(light);
        let on_selected = accent.on_container(light);

        {
            let dropped = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect::<Vec<_>>()
            });
            let mut c = self.core.borrow_mut();
            if !dropped.is_empty() {
                c.enqueue(dropped);
            }
            if !ctx.wants_keyboard_input() {
                if ctx.input(|i| i.key_pressed(egui::Key::Space)) {
                    c.toggle();
                } else if ctx.input(|i| i.key_pressed(egui::Key::M)) {
                    c.toggle_mute();
                } else if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
                    c.focus_search = true;
                } else if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                    if !c.search.is_empty() {
                        c.search.clear();
                    } else if c.group.is_some() {
                        c.group = None;
                    } else if c.page == Page::Playlists && c.playlist.is_some() {
                        c.playlist = None;
                        c.playlist_name.clear();
                    }
                } else if ctx.memory(|m| m.focused().is_none()) {
                    if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) && c.audio.duration > 0.0
                    {
                        let target = (c.audio.position() - 5.0).max(0.0);
                        let _ = c.audio.seek(target);
                    } else if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight))
                        && c.audio.duration > 0.0
                    {
                        let target = (c.audio.position() + 5.0).min(c.audio.duration);
                        let _ = c.audio.seek(target);
                    }
                }
            }
        }

        let is_mini = self.core.borrow().mini;
        if is_mini {
            self.mini_ui(ctx, accent, light, muted);
            let mut c = self.core.borrow_mut();
            if c.dirty && c.scan.is_none() && !ctx.input(|i| i.pointer.any_down()) {
                c.save();
            }
            ctx.request_repaint_after(Duration::from_millis(if c.settings.crossfade {
                30
            } else {
                150
            }));
            return;
        }

        // Bottom transport bar
        egui::TopBottomPanel::bottom("transport")
            .frame(egui::Frame::new().fill(high).inner_margin(12))
            .min_height(104.0)
            .show(ctx, |ui| {
                let mut c = self.core.borrow_mut();
                ui.add_space(2.0);
                let total = c.audio.duration;
                ui.horizontal(|ui| {
                    let preview_or_pos = c.seek_preview.unwrap_or_else(|| c.audio.position());
                    ui.label(RichText::new(stamp(preview_or_pos)).small().color(muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(stamp(total)).small().color(muted));
                        let mut position = preview_or_pos.clamp(0.0, total.max(0.0));
                        ui.spacing_mut().slider_width = ui.available_width().max(60.0);
                        let response = ui.add_enabled(
                            total > 0.0,
                            egui::Slider::new(&mut position, 0.0..=total.max(0.01))
                                .show_value(false)
                                .trailing_fill(true),
                        );
                        if response.changed() {
                            c.seek_preview = Some(position);
                        }
                        if response.drag_stopped() || (response.changed() && !response.dragged()) {
                            if let Err(e) = c.audio.seek(position) {
                                c.status = format!("Seek failed: {e}");
                            }
                            c.seek_preview = None;
                        }
                    });
                });
                ui.add_space(2.0);
                let row_width = ui.available_width();
                let center_width = 232.0_f32;
                let side_width = ((row_width - center_width) / 2.0 - 8.0).max(110.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(side_width, 48.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.add_space(6.0);
                            if let Some(t) = c.current.and_then(|i| c.settings.tracks.get(i)) {
                                ui.add(
                                    egui::Label::new(RichText::new(&t.title).strong()).truncate(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&t.artist).small().color(muted),
                                    )
                                    .truncate(),
                                );
                            } else {
                                ui.label(RichText::new("No track selected").color(muted));
                            }
                        },
                    );
                    ui.allocate_ui_with_layout(
                        Vec2::new(center_width, 48.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            if transport_icon(ui, accent, light, "shuffle", c.settings.shuffle)
                                .on_hover_text("Shuffle")
                                .clicked()
                            {
                                c.settings.shuffle = !c.settings.shuffle;
                                c.dirty = true;
                            }
                            if transport_icon(ui, accent, light, "previous", false)
                                .on_hover_text("Previous")
                                .clicked()
                            {
                                c.previous();
                            }
                            let playing = c.audio.playing();
                            if transport_icon(
                                ui,
                                accent,
                                light,
                                if playing { "pause" } else { "play" },
                                true,
                            )
                            .on_hover_text(if playing { "Pause (Space)" } else { "Play (Space)" })
                            .clicked()
                            {
                                c.toggle();
                            }
                            if transport_icon(ui, accent, light, "next", false)
                                .on_hover_text("Next")
                                .clicked()
                            {
                                c.next(false);
                            }
                            let repeat_label = match c.settings.repeat {
                                Repeat::Off => "Repeat off",
                                Repeat::All => "Repeat all",
                                Repeat::One => "Repeat one",
                            };
                            if transport_icon(
                                ui,
                                accent,
                                light,
                                if c.settings.repeat == Repeat::One {
                                    "repeat1"
                                } else {
                                    "repeat"
                                },
                                c.settings.repeat != Repeat::Off,
                            )
                            .on_hover_text(repeat_label)
                            .clicked()
                            {
                                c.settings.repeat = match c.settings.repeat {
                                    Repeat::Off => Repeat::All,
                                    Repeat::All => Repeat::One,
                                    Repeat::One => Repeat::Off,
                                };
                                c.dirty = true;
                            }
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}%",
                                (c.settings.volume * 100.0).round() as i32
                            ))
                            .small()
                            .color(muted),
                        );
                        ui.spacing_mut().slider_width = 88.0;
                        let mut vol = c.settings.volume;
                        if ui
                            .add(
                                egui::Slider::new(&mut vol, 0.0..=1.0)
                                    .show_value(false)
                                    .trailing_fill(true),
                            )
                            .on_hover_text("Volume")
                            .changed()
                        {
                            c.set_volume(vol);
                        }
                        let mute_text = if c.settings.volume == 0.0 {
                            "Muted"
                        } else {
                            "Vol"
                        };
                        if ui
                            .add(
                                egui::Button::new(RichText::new(mute_text).small().color(muted))
                                    .frame(false),
                            )
                            .on_hover_text("Mute / unmute (M)")
                            .clicked()
                        {
                            c.toggle_mute();
                        }
                    });
                });
                if !c.status.is_empty() {
                    ui.add(
                        egui::Label::new(RichText::new(c.status.as_str()).small().color(muted))
                            .truncate(),
                    );
                }
            });

        // Left navigation sidebar
        let mut open_mini = false;
        let mut pick_folder = false;
        let mut pick_files = false;
        egui::SidePanel::left("sidebar")
            .frame(egui::Frame::new().fill(container).inner_margin(12))
            .exact_width(196.0)
            .resizable(false)
            .show(ctx, |ui| {
                let mut c = self.core.borrow_mut();
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.label(
                        RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                            .small()
                            .color(muted),
                    );
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt("sidebar_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                                ui.add_space(6.0);
                                ui.label(RichText::new("Pulse").size(26.0).strong());
                                ui.add_space(6.0);
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 30.0],
                                        egui::Button::new("Mini-player"),
                                    )
                                    .clicked()
                                {
                                    open_mini = true;
                                }
                                ui.add_space(6.0);
                                ui.label(RichText::new("Library").small().color(muted));
                                for (page, label) in [
                                    (Page::Songs, "All songs"),
                                    (Page::Artists, "Artists"),
                                    (Page::Albums, "Albums"),
                                    (Page::Favourites, "Favourites"),
                                    (Page::Playlists, "Playlists"),
                                    (Page::Queue, "Queue"),
                                    (Page::Recent, "Recently played"),
                                    (Page::MostPlayed, "Most played"),
                                    (Page::Added, "Recently added"),
                                    (Page::Statistics, "Statistics"),
                                    (Page::Settings, "Settings"),
                                ] {
                                    let active = c.page == page;
                                    let btn = egui::Button::new(
                                        RichText::new(label)
                                            .color(if active { on_selected } else { muted }),
                                    )
                                    .fill(if active {
                                        selected_bg
                                    } else {
                                        Color32::TRANSPARENT
                                    })
                                    .frame(true);
                                    if ui
                                        .add_sized([ui.available_width(), 30.0], btn)
                                        .clicked()
                                    {
                                        c.page = page;
                                        c.playlist = None;
                                        c.playlist_name.clear();
                                        c.confirm_delete_playlist = None;
                                        c.group = None;
                                        c.search.clear();
                                    }
                                }
                                ui.add_space(4.0);
                                ui.separator();
                                let dialog_busy = c.dialog_rx.is_some();
                                if ui
                                    .add_enabled(
                                        !dialog_busy,
                                        egui::Button::new(
                                            RichText::new("+ Add folder").color(on_primary),
                                        )
                                        .fill(primary)
                                        .min_size(Vec2::new(ui.available_width(), 32.0)),
                                    )
                                    .clicked()
                                {
                                    pick_folder = true;
                                }
                                if ui
                                    .add_enabled(
                                        !dialog_busy,
                                        egui::Button::new(
                                            RichText::new("+ Add files").color(primary),
                                        )
                                        .fill(high)
                                        .min_size(Vec2::new(ui.available_width(), 32.0)),
                                    )
                                    .clicked()
                                {
                                    pick_files = true;
                                }

                                if matches!(&c.updates, updates::State::Available(_))
                                    && ui
                                        .add_sized(
                                            [ui.available_width(), 30.0],
                                            egui::Button::new(
                                                RichText::new("Update available").color(primary),
                                            ),
                                        )
                                        .clicked()
                                {
                                    c.page = Page::Settings;
                                    c.group = None;
                                }
                                ui.add_enabled_ui(c.scan.is_none(), |ui| {
                                    ui.menu_button("Library actions", |ui| {
                                        if ui.button("Clear library (keep files)").clicked() {
                                            c.clear();
                                            ui.close_menu();
                                        }
                                    });
                                });
                            });
                        });
                });
            });
        if open_mini {
            self.set_mini(ctx, true);
        }
        if pick_folder {
            self.start_folder_picker(ctx, frame);
        } else if pick_files {
            self.start_files_picker(ctx, frame);
        }

        // Right Now Playing panel
        egui::SidePanel::right("now_playing")
            .frame(egui::Frame::new().fill(container).inner_margin(12))
            .exact_width(232.0)
            .resizable(false)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("now_playing_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut c = self.core.borrow_mut();
                        ui.add_space(6.0);
                        ui.label(RichText::new("Now playing").size(18.0));
                        ui.add_space(10.0);
                        if let Some(cover) = &self.cover {
                            let size = cover.size_vec2();
                            let factor = (204.0 / size.x).min(204.0 / size.y);
                            ui.add(
                                egui::Image::new((cover.id(), size))
                                    .corner_radius(14.0)
                                    .fit_to_exact_size(size * factor),
                            );
                        } else {
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::splat(204.0), egui::Sense::hover());
                            ui.painter().rect_filled(rect, 16.0, high);
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "♪",
                                egui::FontId::proportional(54.0),
                                muted,
                            );
                        }
                        let mut jump_artist = None;
                        let mut jump_album = None;
                        if let Some(track) = c.current.and_then(|i| c.settings.tracks.get(i)) {
                            let title = track.title.clone();
                            let artist = track.artist.clone();
                            let album = track.album.clone();
                            let path = track.path.clone();
                            let ext = path
                                .extension()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .to_uppercase();
                            let plays = c
                                .settings
                                .listening
                                .get(&path)
                                .map_or(0, |s| s.plays);
                            let duration = stamp(track.seconds);

                            ui.add_space(12.0);
                            ui.label(RichText::new(title).size(20.0).strong());
                            if ui
                                .add(
                                    egui::Label::new(RichText::new(&artist).color(muted))
                                        .sense(egui::Sense::click()),
                                )
                                .on_hover_text("View artist")
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                jump_artist = Some(artist);
                            }
                            if ui
                                .add(
                                    egui::Label::new(RichText::new(&album).small().color(muted))
                                        .sense(egui::Sense::click()),
                                )
                                .on_hover_text("View album")
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                jump_album = Some(album);
                            }
                            ui.separator();
                            ui.horizontal_wrapped(|ui| {
                                if !ext.is_empty() {
                                    ui.label(RichText::new(ext).small().color(primary));
                                }
                                ui.label(RichText::new(format!("· {duration}")).small().color(muted));
                                if plays > 0 {
                                    ui.label(
                                        RichText::new(format!("· {plays} plays"))
                                            .small()
                                            .color(muted),
                                    );
                                }
                            });
                            ui.add_space(8.0);
                            let fav = c.settings.favourites.contains(&path);
                            if ui
                                .button(if fav {
                                    "♥ Favourited"
                                } else {
                                    "♡ Favourite"
                                })
                                .clicked()
                            {
                                c.favourite(path);
                            }
                        } else {
                            ui.add_space(10.0);
                            ui.heading("Nothing playing");
                            ui.label(RichText::new("Choose a song to begin.").color(muted));
                        }
                        if let Some(artist) = jump_artist {
                            c.page = Page::Artists;
                            c.group = Some(artist);
                            c.playlist = None;
                            c.search.clear();
                        } else if let Some(album) = jump_album {
                            c.page = Page::Albums;
                            c.group = Some(album);
                            c.playlist = None;
                            c.search.clear();
                        }
                    });
            });

        // Main central content
        egui::CentralPanel::default().show(ctx, |ui| {
            let mut c = self.core.borrow_mut();
            ui.add_space(10.0);

            if c.page == Page::Settings {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading(RichText::new("Settings").size(32.0));
                    ui.add_space(12.0);

                    ui.heading("Album artwork");
                    if ui
                        .checkbox(
                            &mut c.settings.online_artwork,
                            "Automatically find missing album artwork",
                        )
                        .changed()
                    {
                        c.cover_online_loaded = false;
                        c.dirty = true;
                    }
                    ui.label("Searches public music catalogues using song metadata. Local artwork takes priority; music files are not modified.");
                    ui.separator();

                    ui.heading("Discord Rich Presence");
                    if ui
                        .checkbox(
                            &mut c.settings.discord_enabled,
                            "Share current song with Discord",
                        )
                        .changed()
                    {
                        c.dirty = true;
                    }
                    ui.label(c.discord.status());
                    ui.label("Shares song, artist and album while playing. Searches public music catalogues for cover art using song metadata. Pausing clears presence. Requires Discord desktop.");
                    ui.separator();

                    ui.heading("Playback transitions");
                    if ui
                        .checkbox(&mut c.settings.crossfade, "Enable crossfade")
                        .changed()
                    {
                        if !c.settings.crossfade {
                            c.audio.cancel_fade();
                        }
                        c.dirty = true;
                    }
                    if ui
                        .add_enabled(
                            c.settings.crossfade,
                            egui::Slider::new(&mut c.settings.crossfade_seconds, 1.0..=12.0)
                                .step_by(1.0)
                                .suffix(" s")
                                .text("Crossfade duration"),
                        )
                        .changed()
                    {
                        c.dirty = true;
                    }
                    ui.label("Automatic transitions only. Short tracks and Repeat One use normal playback.");
                    ui.separator();

                    ui.heading("Audio equaliser");
                    let old_eq = c.settings.equalizer;
                    ui.checkbox(&mut c.settings.equalizer.enabled, "Enable equaliser");
                    let preset = equalizer::PRESETS
                        .iter()
                        .find(|(_, bands)| *bands == c.settings.equalizer.bands)
                        .map(|(name, _)| *name)
                        .unwrap_or("Custom");
                    egui::ComboBox::from_id_salt("eq-preset")
                        .selected_text(preset)
                        .show_ui(ui, |ui| {
                            for (name, bands) in equalizer::PRESETS {
                                if ui.selectable_label(preset == name, name).clicked() {
                                    c.settings.equalizer.bands = bands;
                                }
                            }
                        });
                    ui.add_enabled_ui(c.settings.equalizer.enabled, |ui| {
                        egui::Grid::new("eq-grid")
                            .num_columns(2)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
                                for (i, label) in equalizer::LABELS.iter().enumerate() {
                                    ui.label(RichText::new(*label).color(muted));
                                    ui.add(
                                        egui::Slider::new(
                                            &mut c.settings.equalizer.bands[i],
                                            -12.0..=12.0,
                                        )
                                        .step_by(0.5)
                                        .suffix(" dB"),
                                    );
                                    ui.end_row();
                                }
                            });
                    });
                    if ui.button("Reset to flat").clicked() {
                        c.settings.equalizer.bands = [0.0; 10];
                    }
                    ui.label("Automatic headroom reduces volume when boosting frequencies.");
                    if old_eq != c.settings.equalizer {
                        c.audio.equalizer.set(c.settings.equalizer);
                        c.dirty = true;
                    }
                    ui.separator();

                    ui.heading("Updates");
                    if ui
                        .checkbox(&mut c.settings.auto_check_updates, "Check for updates on startup")
                        .changed()
                    {
                        c.dirty = true;
                    }
                    c.updates.ui(ui);
                    ui.separator();

                    ui.heading("Appearance");
                    let old_theme = c.settings.theme;
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut c.settings.theme, Theme::Dark, "Dark");
                        ui.selectable_value(&mut c.settings.theme, Theme::Light, "Light");
                        ui.selectable_value(&mut c.settings.theme, Theme::System, "System");
                    });
                    if old_theme != c.settings.theme {
                        c.dirty = true;
                        ctx.request_repaint();
                    }
                    if ui
                        .checkbox(
                            &mut c.settings.restore_playback,
                            "Restore last track, position and queue",
                        )
                        .changed()
                    {
                        c.dirty = true;
                    }
                    let pin_cb = ui.add_enabled(
                        !is_wayland,
                        egui::Checkbox::new(
                            &mut c.settings.mini_on_top,
                            if is_wayland {
                                "Keep mini-player above other windows (not supported on native Wayland)"
                            } else {
                                "Keep mini-player above other windows"
                            },
                        ),
                    );
                    if !is_wayland && pin_cb.changed() {
                        c.dirty = true;
                    }
                    ui.separator();

                    ui.heading("Desktop integration");
                    if ui
                        .checkbox(&mut c.settings.media_controls, "Enable system media controls")
                        .changed()
                    {
                        c.dirty = true;
                    }
                    if ui
                        .checkbox(
                            &mut c.settings.auto_resume,
                            "Automatically resume playback on startup",
                        )
                        .changed()
                    {
                        c.dirty = true;
                    }
                    if ui
                        .add_enabled(
                            tray,
                            egui::Checkbox::new(&mut c.settings.close_to_tray, "Close to system tray"),
                        )
                        .changed()
                    {
                        c.dirty = true;
                    }
                    let min_tray = ui.add_enabled(
                        tray && !is_wayland,
                        egui::Checkbox::new(
                            &mut c.settings.minimise_to_tray,
                            if is_wayland {
                                "Minimise to system tray (not supported on native Wayland)"
                            } else {
                                "Minimise to system tray"
                            },
                        ),
                    );
                    if !is_wayland && min_tray.changed() {
                        c.dirty = true;
                    }
                    if let Some(d) = &c.desktop {
                        ui.collapsing("Media integration diagnostics", |ui| {
                            ui.label(format!("Display server: {}", d.backend_name()));
                            ui.label(if cfg!(windows) {
                                "Media controls: Native Windows SMTC"
                            } else {
                                "Media controls: MPRIS (Souvlaki)"
                            });
                            ui.label(format!("System tray: {}", d.tray_backend_name()));
                            ui.label(
                                d.media_error
                                    .as_deref()
                                    .unwrap_or("No media API errors reported"),
                            );
                            if let Some(e) = &d.tray_error {
                                ui.label(format!("System tray error: {e}"));
                            }
                            if ui.button("Copy diagnostics").clicked() {
                                ui.ctx().copy_text(format!(
                                    "Display: {}\nTray: {} ({:?})\nMedia: {:?}",
                                    d.backend_name(),
                                    d.tray_backend_name(),
                                    d.tray_error,
                                    d.media_error
                                ));
                            }
                        });
                    }
                    ui.separator();

                    ui.label("Material 3 accent colour");
                    if ui
                        .checkbox(&mut c.settings.dynamic_accent, "Use album artwork colours")
                        .changed()
                    {
                        c.dirty = true;
                        ctx.request_repaint();
                    }
                    ui.horizontal_wrapped(|ui| {
                        for choice in Accent::ALL {
                            let label = choice.label();
                            let selected = !c.settings.dynamic_accent && c.settings.accent == choice;
                            let mut btn = egui::Button::new(
                                RichText::new(label).color(choice.on_primary(false)),
                            )
                            .fill(choice.color());
                            if selected {
                                btn = btn.stroke(egui::Stroke::new(
                                    2.0_f32,
                                    ui.visuals().text_color(),
                                ));
                            }
                            if ui.add(btn).clicked() {
                                c.settings.accent = choice;
                                c.settings.dynamic_accent = false;
                                Self::apply_style(ctx, choice, light);
                                c.dirty = true;
                                ctx.request_repaint();
                            }
                        }
                    });
                    ui.separator();

                    ui.heading("Listening statistics");
                    if c.reset_stats {
                        ui.label("Permanently reset all listening history and play counts?");
                        ui.horizontal(|ui| {
                            if ui.button("Confirm reset").clicked() {
                                c.settings.listening.clear();
                                c.session_seconds = 0.0;
                                c.session_counted = false;
                                c.listen_tick = Instant::now();
                                c.reset_stats = false;
                                c.dirty = true;
                            }
                            if ui.button("Cancel").clicked() {
                                c.reset_stats = false;
                            }
                        });
                    } else if ui.button("Reset listening statistics").clicked() {
                        c.reset_stats = true;
                    }
                    ui.separator();

                    ui.heading("Library");
                    let old = (c.settings.sort, c.settings.descending);
                    egui::ComboBox::from_id_salt("library-sort")
                        .selected_text(c.settings.sort.label())
                        .show_ui(ui, |ui| {
                            for sort in Sort::ALL {
                                ui.selectable_value(&mut c.settings.sort, sort, sort.label());
                            }
                        });
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut c.settings.descending, false, "Ascending");
                        ui.selectable_value(&mut c.settings.descending, true, "Descending");
                    });
                    if old != (c.settings.sort, c.settings.descending) {
                        c.dirty = true;
                    }
                    ui.label("Sorting also controls sequential playback. Track numbers come from audio tags; unnumbered tracks appear last.");
                    if ui.button("Reset appearance and sorting").clicked() {
                        c.settings.accent = Accent::default();
                        c.settings.dynamic_accent = false;
                        c.settings.sort = Sort::default();
                        c.settings.descending = false;
                        Self::apply_style(ctx, c.settings.accent, light);
                        c.dirty = true;
                        ctx.request_repaint();
                    }
                });
                return;
            }

            if c.page == Page::Statistics {
                ui.heading(RichText::new("Listening statistics").size(32.0));
                let mut artists = HashMap::<&str, f64>::new();
                let mut albums = HashMap::<(&str, &str), f64>::new();
                let mut tracks = Vec::new();
                let mut seconds = 0.0;
                let mut plays = 0u64;
                for t in &c.settings.tracks {
                    if let Some(st) = c.settings.listening.get(&t.path) {
                        seconds += st.seconds;
                        plays = plays.saturating_add(st.plays);
                        if st.seconds > 0.0 {
                            *artists.entry(t.artist.as_str()).or_default() += st.seconds;
                            *albums.entry((t.artist.as_str(), t.album.as_str())).or_default() +=
                                st.seconds;
                            tracks.push((t, st));
                        }
                    }
                }
                ui.label(format!("Listening time: {}", stamp(seconds as f32)));
                ui.label(format!("Qualified plays: {plays}"));
                ui.label(
                    RichText::new("Plays count after 30 seconds or half a short track (minimum one second). Statistics cover your current library.")
                        .small()
                        .color(muted),
                );
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let mut artists: Vec<_> = artists.into_iter().collect();
                    artists.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
                    ui.heading("Top artists");
                    if artists.is_empty() {
                        ui.label(RichText::new("No listening activity yet.").color(muted));
                    }
                    for (name, time) in artists.into_iter().take(10) {
                        ui.label(format!("{name} — {}", stamp(time as f32)));
                    }
                    ui.add_space(8.0);
                    let mut albums: Vec<_> = albums.into_iter().collect();
                    albums.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
                    ui.heading("Top albums");
                    if albums.is_empty() {
                        ui.label(RichText::new("No listening activity yet.").color(muted));
                    }
                    for ((artist, album), time) in albums.into_iter().take(10) {
                        ui.label(format!("{album} — {artist} · {}", stamp(time as f32)));
                    }
                    ui.add_space(8.0);
                    tracks.sort_by(|a, b| b.1.seconds.total_cmp(&a.1.seconds));
                    ui.heading("Top tracks");
                    if tracks.is_empty() {
                        ui.label(RichText::new("No listening activity yet.").color(muted));
                    }
                    for (t, st) in tracks.into_iter().take(10) {
                        ui.label(format!(
                            "{} — {} · {}",
                            t.title,
                            t.artist,
                            stamp(st.seconds as f32)
                        ));
                    }
                });
                return;
            }

            if c.page == Page::Queue {
                ui.heading(RichText::new("Playback queue").size(32.0));
                ui.add_space(6.0);
                if ui
                    .add_enabled(!c.queue.is_empty(), egui::Button::new("Clear queue"))
                    .clicked()
                {
                    c.queue.clear();
                    c.dirty = true;
                }
                ui.separator();
                let mut action = None;
                let mut play_idx = None;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (i, path) in c.queue.iter().enumerate() {
                        ui.push_id(i, |ui| {
                            ui.horizontal(|ui| {
                                if ui.add_enabled(i > 0, egui::Button::new("↑")).clicked() {
                                    action = Some((i, 0));
                                }
                                if ui
                                    .add_enabled(i + 1 < c.queue.len(), egui::Button::new("↓"))
                                    .clicked()
                                {
                                    action = Some((i, 1));
                                }
                                if ui.button("Play").clicked() {
                                    action = Some((i, 3));
                                }
                                if ui.button("Remove").clicked() {
                                    action = Some((i, 2));
                                }
                                if let Some(t) = c.settings.tracks.iter().find(|t| &t.path == path)
                                {
                                    ui.add(
                                        egui::Label::new(format!(
                                            "{} — {} · {}",
                                            t.title,
                                            t.artist,
                                            stamp(t.seconds)
                                        ))
                                        .truncate(),
                                    );
                                } else {
                                    ui.label(RichText::new("Missing track").color(muted));
                                }
                            });
                        });
                    }
                });
                if let Some((i, op)) = action {
                    match op {
                        0 => c.queue.swap(i, i - 1),
                        1 => c.queue.swap(i, i + 1),
                        3 => {
                            if let Some(path) = c.queue.remove(i) {
                                play_idx = c.settings.tracks.iter().position(|t| t.path == path);
                            }
                        }
                        _ => {
                            c.queue.remove(i);
                        }
                    }
                    c.dirty = true;
                }
                if let Some(idx) = play_idx {
                    c.play(idx, true);
                }
                if c.queue.is_empty() {
                    ui.label(
                        RichText::new("Queue is empty. Right-click a song to add it.")
                            .color(muted),
                    );
                }
                return;
            }

            if c.page == Page::Playlists {
                ui.horizontal(|ui| {
                    let edit = ui.text_edit_singleline(&mut c.playlist_name);
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let name = c.playlist_name.trim().to_owned();
                    if let Some(i) = c.playlist {
                        if (ui.button("Rename").clicked() || enter) && !name.is_empty() {
                            c.settings.playlists[i].name = name;
                            c.dirty = true;
                        }
                        if c.confirm_delete_playlist == Some(i) {
                            if ui.button("Confirm delete").clicked() {
                                c.settings.playlists.remove(i);
                                c.playlist = None;
                                c.playlist_name.clear();
                                c.confirm_delete_playlist = None;
                                c.dirty = true;
                            }
                            if ui.button("Cancel").clicked() {
                                c.confirm_delete_playlist = None;
                            }
                        } else if ui.button("Delete playlist").clicked() {
                            if c.settings.playlists[i].tracks.is_empty() {
                                c.settings.playlists.remove(i);
                                c.playlist = None;
                                c.playlist_name.clear();
                                c.dirty = true;
                            } else {
                                c.confirm_delete_playlist = Some(i);
                            }
                        }
                        if ui.button("< Back").clicked() {
                            c.playlist = None;
                            c.playlist_name.clear();
                            c.confirm_delete_playlist = None;
                        }
                    } else if (ui.button("Create playlist").clicked() || enter) && !name.is_empty()
                    {
                        c.settings.playlists.push(Playlist {
                            name,
                            tracks: Vec::new(),
                        });
                        c.playlist_name.clear();
                        c.dirty = true;
                    }
                });
                if c.playlist.is_none() {
                    ui.separator();
                    if c.settings.playlists.is_empty() {
                        ui.label(
                            RichText::new("No playlists yet. Enter a name above to create one.")
                                .color(muted),
                        );
                    } else {
                        let mut open_playlist = None;
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            for (i, p) in c.settings.playlists.iter().enumerate() {
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 34.0],
                                        egui::Button::new(format!(
                                            "{}  ·  {} tracks",
                                            p.name,
                                            p.tracks.len()
                                        )),
                                    )
                                    .clicked()
                                {
                                    open_playlist = Some((i, p.name.clone()));
                                }
                            }
                        });
                        if let Some((i, name)) = open_playlist {
                            c.playlist = Some(i);
                            c.playlist_name = name;
                            c.confirm_delete_playlist = None;
                        }
                    }
                    return;
                }
                if let Some(i) = c.playlist {
                    let count = c.settings.playlists[i].tracks.len();
                    if ui
                        .add_enabled(count > 0, egui::Button::new("Queue playlist"))
                        .clicked()
                    {
                        let paths = c.settings.playlists[i].tracks.clone();
                        let name = c.settings.playlists[i].name.clone();
                        c.queue.extend(paths);
                        c.dirty = true;
                        c.status = format!("Queued {count} tracks from {name}");
                    }
                }
            }

            let title = c.group.clone().unwrap_or_else(|| {
                match c.page {
                    Page::Songs => "All songs",
                    Page::Artists => "Artists",
                    Page::Albums => "Albums",
                    Page::Settings => "Settings",
                    Page::Favourites => "Favourites",
                    Page::Playlists => c
                        .playlist
                        .and_then(|i| c.settings.playlists.get(i))
                        .map_or("Playlist", |p| p.name.as_str()),
                    Page::Queue => "Queue",
                    Page::Recent => "Recently played",
                    Page::MostPlayed => "Most played",
                    Page::Added => "Recently added",
                    Page::Statistics => "Statistics",
                }
                .into()
            });
            ui.heading(RichText::new(title).size(32.0));
            ui.label(
                RichText::new(format!("{} tracks in your library", c.settings.tracks.len()))
                    .color(muted),
            );
            ui.add_space(8.0);
            let search_edit = ui.add_sized(
                [ui.available_width(), 40.0],
                egui::TextEdit::singleline(&mut c.search)
                    .hint_text("Search songs, artists or albums... (Ctrl+F)")
                    .desired_width(f32::INFINITY),
            );
            if c.focus_search {
                search_edit.request_focus();
                c.focus_search = false;
            }
            ui.add_space(6.0);
            if c.group.is_some() && ui.button("< Back").clicked() {
                c.group = None;
                c.search.clear();
            }
            ui.separator();
            if c.settings.tracks.is_empty() {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    ui.heading("No music in your library");
                    ui.label("Import a music folder or drop some audio files.");
                });
                return;
            }

            let q = c.search.to_lowercase();

            if c.page == Page::Albums && c.group.is_none() {
                struct AlbumCard {
                    cover_path: PathBuf,
                    artists: HashSet<String>,
                    count: usize,
                }
                let mut albums: BTreeMap<String, AlbumCard> = BTreeMap::new();
                for t in &c.settings.tracks {
                    if format!("{} {}", t.album, t.artist)
                        .to_lowercase()
                        .contains(&q)
                    {
                        let entry = albums.entry(t.album.clone()).or_insert_with(|| AlbumCard {
                            cover_path: t.path.clone(),
                            artists: HashSet::new(),
                            count: 0,
                        });
                        entry.artists.insert(t.artist.clone());
                        entry.count += 1;
                    }
                }
                let mut open_album = None;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (name, card) in albums {
                            let path = card.cover_path;
                            let subtitle = if card.artists.len() == 1 {
                                card.artists.into_iter().next().unwrap_or_default()
                            } else {
                                "Various artists".into()
                            };
                            ui.push_id(&name, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(136.0);
                                    if !self.album_covers.contains_key(&path)
                                        && self.cover_jobs.len() < 4
                                        && self.cover_jobs.insert(path.clone())
                                    {
                                        let tx = c.cover_tx.clone();
                                        let job_path = path.clone();
                                        let ctx = ctx.clone();
                                        std::thread::spawn(move || {
                                            let image = library::cover(&job_path).map(|im| {
                                                image::imageops::thumbnail(&im, 128, 128)
                                            });
                                            let _ = tx.send((job_path, image));
                                            ctx.request_repaint();
                                        });
                                    }
                                    let (rect, response) = ui.allocate_exact_size(
                                        Vec2::splat(132.0),
                                        egui::Sense::click(),
                                    );
                                    ui.painter().rect_filled(rect, 12.0, high);
                                    if let Some(Some(tex)) = self.album_covers.get(&path) {
                                        ui.painter().image(
                                            tex.id(),
                                            rect,
                                            egui::Rect::from_min_max(
                                                egui::pos2(0.0, 0.0),
                                                egui::pos2(1.0, 1.0),
                                            ),
                                            Color32::WHITE,
                                        );
                                    } else {
                                        ui.painter().text(
                                            rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            "♪",
                                            egui::FontId::proportional(32.0),
                                            muted,
                                        );
                                    }
                                    if response.hovered() {
                                        ui.painter().rect_stroke(
                                            rect,
                                            12.0,
                                            egui::Stroke::new(2.0_f32, primary),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    let title_resp = ui
                                        .add(
                                            egui::Label::new(RichText::new(&name).strong())
                                                .truncate()
                                                .sense(egui::Sense::click()),
                                        )
                                        .on_hover_text(&name);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "{subtitle} · {}",
                                                card.count
                                            ))
                                            .small()
                                            .color(muted),
                                        )
                                        .truncate(),
                                    );
                                    if response.clicked() || title_resp.clicked() {
                                        open_album = Some(name.clone());
                                    }
                                });
                            });
                        }
                    });
                });
                if let Some(name) = open_album {
                    c.group = Some(name);
                    c.search.clear();
                }
                return;
            }

            if c.page == Page::Artists && c.group.is_none() {
                let mut groups = BTreeMap::<String, usize>::new();
                for t in &c.settings.tracks {
                    if t.artist.to_lowercase().contains(&q) {
                        *groups.entry(t.artist.clone()).or_default() += 1;
                    }
                }
                let mut open_artist = None;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (name, count) in groups {
                        let width = (ui.available_width() - 8.0).max(160.0);
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(width, 36.0), egui::Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(rect, 10.0, high);
                        }
                        ui.painter().text(
                            egui::pos2(rect.left() + 12.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            &name,
                            egui::FontId::proportional(14.0),
                            ui.visuals().text_color(),
                        );
                        ui.painter().text(
                            egui::pos2(rect.right() - 12.0, rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            format!("{count} tracks"),
                            egui::FontId::proportional(12.0),
                            muted,
                        );
                        if resp.clicked() {
                            open_artist = Some(name);
                        }
                    }
                });
                if let Some(name) = open_artist {
                    c.group = Some(name);
                    c.search.clear();
                }
                return;
            }

            let mut indices: Vec<_> = c
                .ordered_indices()
                .into_iter()
                .filter(|&i| {
                    let t = &c.settings.tracks[i];
                    let matches_group = c.group.as_ref().is_none_or(|g| {
                        if c.page == Page::Artists {
                            &t.artist == g
                        } else {
                            &t.album == g
                        }
                    });
                    let included = match c.page {
                        Page::Recent | Page::MostPlayed => {
                            c.settings.listening.get(&t.path).is_some_and(|s| s.plays > 0)
                        }
                        Page::Favourites => c.settings.favourites.contains(&t.path),
                        Page::Playlists => c
                            .playlist
                            .is_some_and(|p| c.settings.playlists[p].tracks.contains(&t.path)),
                        _ => true,
                    };
                    included
                        && matches_group
                        && (q.is_empty()
                            || [&t.title, &t.artist, &t.album]
                                .iter()
                                .any(|s| s.to_lowercase().contains(&q)))
                })
                .collect();

            match c.page {
                Page::Recent => indices.sort_by_key(|&i| {
                    std::cmp::Reverse(c.settings.listening[&c.settings.tracks[i].path].last_played)
                }),
                Page::MostPlayed => indices.sort_by_key(|&i| {
                    std::cmp::Reverse(c.settings.listening[&c.settings.tracks[i].path].plays)
                }),
                Page::Added => indices.sort_by_key(|&i| std::cmp::Reverse(i)),
                _ => {}
            }

            if indices.is_empty() {
                ui.label(RichText::new("No matching tracks yet.").color(muted));
            }
            if matches!(c.page, Page::Recent | Page::MostPlayed | Page::Added)
                && !indices.is_empty()
                && ui.button("Queue these tracks").clicked()
            {
                let queued: Vec<_> = indices
                    .iter()
                    .map(|&i| c.settings.tracks[i].path.clone())
                    .collect();
                c.queue.extend(queued);
                c.dirty = true;
            }

            let mut play = None;
            let mut remove = None;
            let mut fav_toggle = None;
            let mut queue_front = None;
            let mut queue_back = None;
            let mut add_to_playlist: Option<(usize, PathBuf)> = None;
            let mut remove_from_playlist: Option<(usize, PathBuf)> = None;

            let table_width = (ui.available_width() - 14.0).max(220.0);
            let fixed = 34.0 + 28.0 + 54.0;
            let flex = (table_width - fixed).max(90.0);
            let cols = [34.0, flex * 0.44, flex * 0.28, flex * 0.28, 28.0, 54.0];

            let draw_columns = |ui: &mut egui::Ui,
                                rect: egui::Rect,
                                values: [&str; 6],
                                color: Color32,
                                fav_color: Color32,
                                header: bool| {
                let mut x = rect.left();
                for (j, value) in values.iter().enumerate() {
                    let cell = egui::Rect::from_min_size(
                        egui::pos2(x + 4.0, rect.top()),
                        Vec2::new((cols[j] - 8.0).max(1.0), rect.height()),
                    );
                    let painter = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
                    let font = egui::FontId::proportional(if header { 12.0 } else { 13.0 });
                    let col_color = if header || j == 5 {
                        muted
                    } else if j == 4 {
                        fav_color
                    } else {
                        color
                    };
                    let (pos, align) = if j == 5 {
                        (cell.right_center(), egui::Align2::RIGHT_CENTER)
                    } else if j == 4 || j == 0 {
                        (cell.center(), egui::Align2::CENTER_CENTER)
                    } else {
                        (cell.left_center(), egui::Align2::LEFT_CENTER)
                    };
                    painter.text(pos, align, value, font, col_color);
                    x += cols[j];
                }
            };

            let (header, _) =
                ui.allocate_exact_size(Vec2::new(table_width, 28.0), egui::Sense::hover());
            draw_columns(
                ui,
                header,
                [
                    "#",
                    "Title",
                    "Artist",
                    "Album",
                    "♥",
                    if c.page == Page::MostPlayed {
                        "Plays"
                    } else {
                        "Time"
                    },
                ],
                muted,
                muted,
                true,
            );
            ui.separator();

            let playlists_meta: Vec<(usize, String)> = c
                .settings
                .playlists
                .iter()
                .enumerate()
                .map(|(idx, p)| (idx, p.name.clone()))
                .collect();
            let active_playlist = c.playlist;

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show_rows(ui, 42.0, indices.len(), |ui, rows| {
                    for row in rows {
                        let i = indices[row];
                        let t = &c.settings.tracks[i];
                        let (rect, response) =
                            ui.allocate_exact_size(Vec2::new(table_width, 42.0), egui::Sense::click());
                        let is_selected = c.selected == Some(i);
                        let is_current = c.current == Some(i);
                        if is_selected || response.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                12.0,
                                if is_selected { selected_bg } else { high },
                            );
                        }
                        let number = if is_current {
                            if c.audio.playing() {
                                "II".to_owned()
                            } else {
                                "▶".to_owned()
                            }
                        } else if response.hovered() {
                            "▶".to_owned()
                        } else {
                            t.number.map(|n| n.to_string()).unwrap_or_else(|| "—".into())
                        };
                        let duration = if c.page == Page::MostPlayed {
                            c.settings
                                .listening
                                .get(&t.path)
                                .map_or(0, |s| s.plays)
                                .to_string()
                        } else {
                            stamp(t.seconds)
                        };
                        let is_fav = c.settings.favourites.contains(&t.path);
                        let fav_str = if is_fav {
                            "♥"
                        } else if response.hovered() {
                            "♡"
                        } else {
                            ""
                        };
                        let fav_color = if is_fav { primary } else { muted };
                        let color = if is_current {
                            primary
                        } else if is_selected {
                            on_selected
                        } else {
                            ui.visuals().text_color()
                        };
                        draw_columns(
                            ui,
                            rect,
                            [&number, &t.title, &t.artist, &t.album, fav_str, &duration],
                            color,
                            fav_color,
                            false,
                        );
                        let path = t.path.clone();
                        if response.clicked() {
                            c.selected = Some(i);
                            if let Some(pos) = response.interact_pointer_pos() {
                                let fav_x_start = rect.left() + cols[0] + cols[1] + cols[2] + cols[3];
                                let fav_x_end = fav_x_start + cols[4];
                                if pos.x < rect.left() + cols[0] {
                                    play = Some(i);
                                } else if pos.x >= fav_x_start && pos.x <= fav_x_end {
                                    fav_toggle = Some(path.clone());
                                }
                            }
                        }
                        if response.double_clicked() {
                            play = Some(i);
                        }
                        response.context_menu(|ui| {
                            if ui.button("Play now").clicked() {
                                play = Some(i);
                                ui.close_menu();
                            }
                            if ui.button("Play next").clicked() {
                                queue_front = Some(path.clone());
                                ui.close_menu();
                            }
                            if ui.button("Add to queue").clicked() {
                                queue_back = Some(path.clone());
                                ui.close_menu();
                            }
                            if ui
                                .button(if is_fav {
                                    "Remove favourite"
                                } else {
                                    "Add favourite"
                                })
                                .clicked()
                            {
                                fav_toggle = Some(path.clone());
                                ui.close_menu();
                            }
                            ui.menu_button("Add to playlist", |ui| {
                                if playlists_meta.is_empty() {
                                    ui.add_enabled(false, egui::Button::new("No playlists yet"));
                                } else {
                                    for (p_idx, p_name) in &playlists_meta {
                                        if ui.button(p_name).clicked() {
                                            add_to_playlist = Some((*p_idx, path.clone()));
                                            ui.close_menu();
                                        }
                                    }
                                }
                            });
                            if let Some(j) = active_playlist {
                                if ui.button("Remove from playlist").clicked() {
                                    remove_from_playlist = Some((j, path.clone()));
                                    ui.close_menu();
                                }
                            }
                            if ui.button("Open file location").clicked() {
                                if let Some(parent) = path.parent() {
                                    let command = if cfg!(windows) {
                                        "explorer"
                                    } else if cfg!(target_os = "macos") {
                                        "open"
                                    } else {
                                        "xdg-open"
                                    };
                                    let _ = std::process::Command::new(command).arg(parent).spawn();
                                }
                                ui.close_menu();
                            }
                            if ui.button("Remove from library (keep file)").clicked() {
                                remove = Some(i);
                                ui.close_menu();
                            }
                        });
                    }
                });

            if let Some(path) = fav_toggle {
                c.favourite(path);
            }
            if let Some(path) = queue_front {
                c.queue.push_front(path);
                c.dirty = true;
            }
            if let Some(path) = queue_back {
                c.queue.push_back(path);
                c.dirty = true;
            }
            if let Some((p_idx, path)) = add_to_playlist {
                if let Some(p) = c.settings.playlists.get_mut(p_idx) {
                    if !p.tracks.contains(&path) {
                        p.tracks.push(path);
                        c.dirty = true;
                    }
                }
            }
            if let Some((p_idx, path)) = remove_from_playlist {
                if let Some(p) = c.settings.playlists.get_mut(p_idx) {
                    p.tracks.retain(|p| p != &path);
                    c.dirty = true;
                }
            }
            if let Some(i) = remove {
                c.remove_track(i);
            } else if let Some(i) = play {
                if c.current == Some(i) && c.audio.playing() {
                    c.audio.toggle();
                } else {
                    c.play(i, true);
                }
            }
        });

        let mut c = self.core.borrow_mut();
        if c.dirty && c.scan.is_none() && !ctx.input(|i| i.pointer.any_down()) {
            c.save();
        }
        if c.metadata.is_some()
            || c.scan.is_some()
            || c.dialog_rx.is_some()
            || c.audio.loaded()
        {
            ctx.request_repaint_after(Duration::from_millis(if c.settings.crossfade {
                30
            } else {
                150
            }));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let mut c = self.core.borrow_mut();
        c.save();
        if let Some(d) = &mut c.desktop {
            d.detach_ui();
        }
    }
}

fn artwork_color(img: &image::RgbaImage) -> Option<Accent> {
    let mut bins = [(0u64, 0u64, 0u64, 0u64); 64];
    for p in img.pixels().step_by(8) {
        let [r, g, b, a] = p.0;
        if a < 128 {
            continue;
        }
        let hi = r.max(g).max(b);
        let lo = r.min(g).min(b);
        if hi - lo < 30 || hi < 45 {
            continue;
        }
        let bin = &mut bins[(r as usize / 64) * 16 + (g as usize / 64) * 4 + b as usize / 64];
        bin.0 += 1;
        bin.1 += r as u64;
        bin.2 += g as u64;
        bin.3 += b as u64;
    }
    let &(n, r, g, b) = bins.iter().max_by_key(|v| v.0)?;
    if n == 0 {
        return None;
    }
    let lift = |v: u64| (v / n * 55 / 100 + 110) as u8;
    Some(Accent::Custom([lift(r), lift(g), lift(b)]))
}

fn transport_icon(
    ui: &mut egui::Ui,
    accent: Accent,
    light: bool,
    kind: &str,
    active: bool,
) -> egui::Response {
    let main = kind == "play" || kind == "pause";
    let (r, response) = ui.allocate_exact_size(
        Vec2::splat(if main { 46.0 } else { 36.0 }),
        egui::Sense::click(),
    );
    let p = ui.painter();
    let c = r.center();
    let primary = accent.primary(light);
    if main {
        p.circle_filled(
            c,
            22.0,
            if response.hovered() {
                primary.gamma_multiply(0.9)
            } else {
                primary
            },
        );
    } else if active || response.hovered() {
        p.rect_filled(
            r,
            16.0,
            if active {
                accent.container(light)
            } else {
                ui.visuals().window_fill
            },
        );
    }
    let color = if main {
        accent.on_primary(light)
    } else if active {
        primary
    } else {
        ui.visuals().widgets.inactive.fg_stroke.color
    };
    let pt = |x: f32, y: f32| c + Vec2::new(x, y);
    let line = |a: (f32, f32), b: (f32, f32)| {
        p.line_segment([pt(a.0, a.1), pt(b.0, b.1)], egui::Stroke::new(1.8_f32, color));
    };
    let triangle = |dir: f32, offset: f32| {
        p.add(egui::Shape::convex_polygon(
            vec![
                pt(offset - 5.0 * dir, -7.0),
                pt(offset - 5.0 * dir, 7.0),
                pt(offset + 6.0 * dir, 0.0),
            ],
            color,
            egui::Stroke::NONE,
        ));
    };
    match kind {
        "play" => triangle(1.0, 1.0),
        "pause" => {
            for x in [-4.0, 4.0] {
                p.rect_filled(
                    egui::Rect::from_center_size(pt(x, 0.0), Vec2::new(3.5, 14.0)),
                    0.0,
                    color,
                );
            }
        }
        "previous" => {
            triangle(-1.0, 1.0);
            line((-7.0, -7.0), (-7.0, 7.0));
        }
        "next" => {
            triangle(1.0, -1.0);
            line((7.0, -7.0), (7.0, 7.0));
        }
        "shuffle" => {
            line((-9.0, -6.0), (-5.0, -6.0));
            line((-5.0, -6.0), (5.0, 6.0));
            line((5.0, 6.0), (9.0, 6.0));
            line((-9.0, 6.0), (-5.0, 6.0));
            line((-5.0, 6.0), (5.0, -6.0));
            line((5.0, -6.0), (9.0, -6.0));
            for y in [-6.0, 6.0] {
                line((5.0, y - 3.0), (9.0, y));
                line((5.0, y + 3.0), (9.0, y));
            }
        }
        _ => {
            line((-8.0, 0.0), (-8.0, -6.0));
            line((-8.0, -6.0), (8.0, -6.0));
            line((8.0, -6.0), (5.0, -9.0));
            line((8.0, -6.0), (5.0, -3.0));
            line((8.0, 0.0), (8.0, 6.0));
            line((8.0, 6.0), (-8.0, 6.0));
            line((-8.0, 6.0), (-5.0, 3.0));
            line((-8.0, 6.0), (-5.0, 9.0));
            if kind == "repeat1" {
                p.text(
                    c,
                    egui::Align2::CENTER_CENTER,
                    "1",
                    egui::FontId::proportional(9.0),
                    color,
                );
            }
        }
    }
    response
}

#[cfg(target_os = "linux")]
fn configure_linux_backend() {
    // Keep native Wayland as the default; X11/XWayland is an explicit opt-in.
    if std::env::var_os("PULSE_FORCE_X11").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return;
    }
    if std::env::var_os("DISPLAY").is_some_and(|display| !display.is_empty()) {
        std::env::remove_var("WAYLAND_DISPLAY");
        std::env::remove_var("WAYLAND_SOCKET");
    }
}

fn main() -> eframe::Result<()> {
    #[cfg(target_os = "linux")]
    configure_linux_backend();
    desktop::register_app_identity();

    let core = Rc::new(RefCell::new(PulseCore::new()));
    loop {
        let (mini, normal_size) = {
            let c = core.borrow();
            (c.mini, c.normal_size)
        };
        let viewport = if mini {
            egui::ViewportBuilder::default()
                .with_app_id("pulse-player")
                .with_title("Pulse Music")
                .with_icon(egui::IconData {
                    rgba: desktop::icon_rgba(),
                    width: 64,
                    height: 64,
                })
                .with_inner_size([420.0, 240.0])
                .with_min_inner_size([360.0, 200.0])
        } else {
            egui::ViewportBuilder::default()
                .with_app_id("pulse-player")
                .with_title("Pulse Music")
                .with_icon(egui::IconData {
                    rgba: desktop::icon_rgba(),
                    width: 64,
                    height: 64,
                })
                .with_inner_size([normal_size.x, normal_size.y])
                .with_min_inner_size([850.0, 540.0])
        };

        let options = eframe::NativeOptions {
            viewport,
            run_and_return: true,
            ..Default::default()
        };
        let core_ref = core.clone();
        eframe::run_native(
            "Pulse Music",
            options,
            Box::new(move |cc| Ok(Box::new(PulseView::new(cc, core_ref)))),
        )?;

        let hidden = {
            let mut c = core.borrow_mut();
            c.save();
            if c.quitting || !c.hidden {
                break;
            }
            c.hidden
        };

        if hidden {
            loop {
                {
                    let mut c = core.borrow_mut();
                    c.tick_background();
                    if c.quitting {
                        c.save();
                        return Ok(());
                    }
                    if !c.hidden {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_decoding() {
        #[cfg(not(windows))]
        assert_eq!(
            uri_to_path("file:///home/user/My%20Music/01%20Song.flac"),
            Some(PathBuf::from("/home/user/My Music/01 Song.flac"))
        );
        #[cfg(windows)]
        assert_eq!(
            uri_to_path("file:///C:/Users/user/My%20Music/01%20Song.flac"),
            Some(PathBuf::from(r"C:\Users\user\My Music\01 Song.flac"))
        );
        assert_eq!(uri_to_path("https://example.com/song.mp3"), None);
    }

    #[test]
    fn light_accent_contrast() {
        for accent in Accent::ALL {
            let p = accent.primary(true);
            let c = accent.container(true);
            // Primary in light mode should be noticeably darker than container fill.
            assert!(p.r() < c.r() && p.g() < c.g() && p.b() < c.b());
        }
    }
}
