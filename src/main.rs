#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod audio;
mod equalizer;
mod library;
mod desktop;
mod updates;
mod discord;

use audio::Audio;
use library::Track;
use eframe::egui::{self, Color32, RichText, Vec2, TextureHandle};
use serde::{Deserialize, Serialize};
use std::{collections::{HashSet, HashMap, VecDeque}, path::PathBuf, sync::mpsc::{self, Receiver, TryRecvError}, time::{Duration, Instant}};

const MUTED: Color32 = Color32::from_rgb(202, 196, 208);
const SURFACE: Color32 = Color32::from_rgb(20, 18, 24);
const CONTAINER: Color32 = Color32::from_rgb(33, 31, 38);
const HIGH: Color32 = Color32::from_rgb(43, 41, 48);

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
enum Accent { Custom([u8; 3]), #[default] Lavender, Blue, Teal, Green, Rose, Amber, Red, Slate, Monochrome }
impl Accent {
    const ALL: [Self; 9] = [Self::Lavender, Self::Blue, Self::Teal, Self::Green, Self::Rose, Self::Amber, Self::Red, Self::Slate, Self::Monochrome];
    fn label(self) -> &'static str { match self { Self::Custom(_) => "Artwork", Self::Lavender => "Lavender", Self::Blue => "Blue", Self::Teal => "Teal", Self::Green => "Green", Self::Rose => "Rose", Self::Amber => "Amber", Self::Red => "Red", Self::Slate => "Slate", Self::Monochrome => "Monochrome" } }
    fn color(self) -> Color32 { let (r,g,b) = match self { Self::Custom([r,g,b]) => (r,g,b), Self::Lavender => (208,188,255), Self::Blue => (168,199,250), Self::Teal => (128,213,200), Self::Green => (181,217,156), Self::Rose => (255,177,200), Self::Amber => (244,192,120), Self::Red => (255,180,171), Self::Slate => (188,199,220), Self::Monochrome => (212,212,212) }; Color32::from_rgb(r,g,b) }
    fn selected(self) -> Color32 { let c = self.color(); Color32::from_rgb(c.r()/4+22,c.g()/4+22,c.b()/4+22) }
    fn on_primary(self) -> Color32 { let c = self.color(); Color32::from_rgb(c.r()/6,c.g()/6,c.b()/6) }
}
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
enum Sort { Number, Title, #[default] Artist, Album, Duration, ImportOrder }
impl Sort {
    const ALL: [Self; 6] = [Self::Number, Self::Title, Self::Artist, Self::Album, Self::Duration, Self::ImportOrder];
    fn label(self) -> &'static str { match self { Self::Number => "Track number", Self::Title => "Title", Self::Artist => "Artist", Self::Album => "Album", Self::Duration => "Duration", Self::ImportOrder => "Import order" } }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
enum Repeat { #[default] Off, All, One }
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
enum Theme { #[default] Dark, Light, System }
impl Theme {
    fn light(self, ctx: &egui::Context) -> bool {
        match self { Self::Dark => false, Self::Light => true, Self::System => ctx.input(|i| i.raw.system_theme == Some(egui::Theme::Light)) }
    }
}
#[derive(Serialize, Deserialize)]
struct Playlist { name: String, tracks: Vec<PathBuf> }
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Listening { plays: u64, seconds: f64, last_played: u64 }

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Settings { online_artwork: bool, discord_enabled: bool, crossfade: bool, crossfade_seconds: f32, equalizer: equalizer::Config, listening: HashMap<PathBuf, Listening>, auto_check_updates: bool, media_controls: bool, close_to_tray: bool, minimise_to_tray: bool, auto_resume: bool, theme: Theme, restore_playback: bool, last_track: Option<PathBuf>, last_position: f32, saved_queue: VecDeque<PathBuf>, mini_on_top: bool, playlists: Vec<Playlist>, favourites: HashSet<PathBuf>, dynamic_accent: bool, tracks: Vec<Track>, volume: f32, shuffle: bool, repeat: Repeat, accent: Accent, sort: Sort, descending: bool }
impl Default for Settings { fn default() -> Self { Self { online_artwork: false, discord_enabled: false, crossfade: false, crossfade_seconds: 8.0, equalizer: equalizer::Config::default(), listening: HashMap::new(), auto_check_updates: true, media_controls: true, close_to_tray: false, minimise_to_tray: false, auto_resume: false, theme: Theme::Dark, restore_playback: true, last_track: None, last_position: 0.0, saved_queue: VecDeque::new(), mini_on_top: false, playlists: Vec::new(), favourites: HashSet::new(), dynamic_accent: false, tracks: Vec::new(), volume: 0.65, shuffle: false, repeat: Repeat::Off, accent: Accent::default(), sort: Sort::default(), descending: false } } }
fn config_path() -> PathBuf { dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("Pulse").join("library.json") }
fn stamp(seconds: f32) -> String { let s = seconds.max(0.0) as u64; if s >= 3600 { format!("{}:{:02}:{:02}", s/3600, s/60%60, s%60) } else { format!("{}:{:02}", s/60, s%60) } }
#[derive(PartialEq, Clone)]
enum Page { Songs, Artists, Albums, Settings, Favourites, Playlists, Queue, Recent, MostPlayed, Added, Statistics }
struct Pulse { discord: discord::Presence, listen_tick: Instant, session_seconds: f64, session_counted: bool, stats_pending: bool, reset_stats: bool, updates: updates::State, desktop: Option<desktop::Desktop>, hidden: bool, quitting: bool, mini: bool, normal_size: Vec2, last_checkpoint: Instant,
    queue: VecDeque<PathBuf>, playlist: Option<usize>, playlist_name: String, artwork_accent: Option<Accent>, album_covers: HashMap<PathBuf, Option<TextureHandle>>, cover_jobs: HashSet<PathBuf>, cover_tx: mpsc::Sender<(PathBuf, Option<image::RgbaImage>)>, cover_rx: Receiver<(PathBuf, Option<image::RgbaImage>)>,
    settings: Settings, audio: Audio, current: Option<usize>, selected: Option<usize>,
    cover: Option<TextureHandle>, search: String, page: Page, group: Option<String>,
    metadata: Option<Receiver<Vec<(usize, PathBuf, Option<u32>)>>>, scan: Option<Receiver<Vec<Track>>>, pending: Vec<PathBuf>, known: HashSet<PathBuf>,
    status: String, history: Vec<usize>, seek_preview: Option<f32>, dirty: bool,
}
impl Pulse {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut settings: Settings = std::fs::read(config_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self::apply_style(&cc.egui_ctx, settings.accent, settings.theme.light(&cc.egui_ctx));
        settings.volume = settings.volume.clamp(0.0, 1.0);
        settings.equalizer.sanitize();
        settings.crossfade_seconds = if settings.crossfade_seconds.is_finite() { settings.crossfade_seconds.clamp(1.0, 12.0) } else { 8.0 };
        let known = settings.tracks.iter().map(|t| t.path.clone()).collect();
        let (cover_tx, cover_rx) = mpsc::channel();
        let mut app = Self { discord: discord::Presence::default(), listen_tick: Instant::now(), session_seconds: 0.0, session_counted: false, stats_pending: false, reset_stats: false, updates: updates::State::default(), desktop: None, hidden: false, quitting: false, mini: false, normal_size: Vec2::new(1280.0,820.0), last_checkpoint: Instant::now(), queue: VecDeque::new(), playlist: None, playlist_name: String::new(), artwork_accent: None, album_covers: HashMap::new(), cover_jobs: HashSet::new(), cover_tx, cover_rx, settings, audio: Audio::new(), current: None, selected: None, cover: None, search: String::new(), page: Page::Songs, group: None, metadata: None, scan: None, pending: Vec::new(), known, status: String::new(), history: Vec::new(), seek_preview: None, dirty: false };
        app.audio.equalizer.set(app.settings.equalizer);
        let missing: Vec<_> = app.settings.tracks.iter().enumerate().filter(|(_, t)| !t.number_checked).map(|(i,t)| (i,t.path.clone())).collect();
        if !missing.is_empty() {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                for chunk in missing.chunks(64) {
                    let batch = chunk.iter().map(|(i,path)| (*i, path.clone(), Track::read(path.clone()).number)).collect();
                    if tx.send(batch).is_err() { break; }
                }
            });
            app.metadata = Some(rx);
        }
        if app.settings.restore_playback {
            app.queue = app.settings.saved_queue.clone();
            if let Some(i) = app.settings.last_track.as_ref().and_then(|p| app.settings.tracks.iter().position(|t| &t.path == p)) {
                let position = app.settings.last_position;
                app.play(i, &cc.egui_ctx, false);
                if app.audio.loaded() {
                    if !app.settings.auto_resume { app.audio.pause(); }
                    if position.is_finite() && position > 0.0 && position < app.audio.duration {
                        if let Err(e) = app.audio.seek(position) { app.status = format!("Restore seek failed: {e}"); }
                    }
                }
            }
        }
        if app.settings.auto_check_updates { app.updates.start(&cc.egui_ctx); }
        app.enqueue(std::env::args_os().skip(1).map(PathBuf::from).collect());
        app
    }
    fn apply_style(ctx: &egui::Context, accent: Accent, light: bool) {
        let mut style = (*ctx.style()).clone();
        style.visuals = if light { egui::Visuals::light() } else { egui::Visuals::dark() };
        style.visuals.panel_fill = if light { Color32::from_rgb(255, 251, 255) } else { SURFACE };
        style.visuals.window_fill = if light { Color32::from_rgb(243, 237, 247) } else { CONTAINER };
        style.visuals.extreme_bg_color = if light { Color32::from_rgb(232, 225, 235) } else { HIGH };
        style.visuals.faint_bg_color = style.visuals.window_fill;
        style.visuals.widgets.inactive.bg_fill = style.visuals.extreme_bg_color;
        style.visuals.widgets.hovered.bg_fill = accent.selected();
        style.visuals.widgets.active.bg_fill = accent.selected();
        style.visuals.selection.bg_fill = accent.selected();
        style.visuals.selection.stroke.color = accent.color();
        style.visuals.override_text_color = Some(if light { Color32::from_rgb(29, 27, 32) } else { Color32::from_rgb(230, 225, 229) });
        style.visuals.widgets.active.fg_stroke.color = accent.color();
        style.visuals.widgets.hovered.fg_stroke.color = accent.color();
        style.visuals.widgets.inactive.fg_stroke.color = if light { Color32::from_rgb(73, 69, 79) } else { MUTED };
        for w in [&mut style.visuals.widgets.noninteractive, &mut style.visuals.widgets.inactive, &mut style.visuals.widgets.hovered, &mut style.visuals.widgets.active, &mut style.visuals.widgets.open] {
            w.corner_radius = egui::CornerRadius::same(16);
            w.bg_stroke = egui::Stroke::NONE;
        }
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(16.0, 8.0);
        ctx.set_style(style);
    }
    // Sample elapsed playback time, not the seekable media position.
    fn sample_listening(&mut self) {
        let elapsed = self.listen_tick.elapsed().as_secs_f64();
        self.listen_tick = Instant::now();
        if !self.audio.playing() || elapsed > 2.0 { return; }
        let Some(track) = self.current.and_then(|i| self.settings.tracks.get(i)) else { return; };
        let entry = self.settings.listening.entry(track.path.clone()).or_default();
        entry.seconds += elapsed;
        self.session_seconds += elapsed;
        let threshold = if self.audio.duration > 0.0 { (self.audio.duration as f64 / 2.0).clamp(1.0, 30.0) } else { 30.0 };
        if !self.session_counted && self.session_seconds >= threshold {
            entry.plays = entry.plays.saturating_add(1);
            entry.last_played = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
            self.session_counted = true;
        }
        self.stats_pending = true;
        if self.session_counted && entry.plays > 0 && self.session_seconds - elapsed < threshold { self.dirty = true; }
    }
    fn save(&mut self) {
        if self.stats_pending { self.dirty = true; self.stats_pending = false; }
        if self.settings.restore_playback {
            let track = self.current.and_then(|i| self.settings.tracks.get(i)).map(|t| t.path.clone());
            let position = if self.audio.loaded() { self.audio.position() } else { 0.0 };
            if self.settings.last_track != track || self.settings.last_position != position || self.settings.saved_queue != self.queue {
                self.settings.last_track = track; self.settings.last_position = position; self.settings.saved_queue = self.queue.clone(); self.dirty = true;
            }
        } else if self.settings.last_track.is_some() || !self.settings.saved_queue.is_empty() || self.settings.last_position != 0.0 {
            self.settings.last_track = None; self.settings.last_position = 0.0; self.settings.saved_queue.clear(); self.dirty = true;
        }
        if !self.dirty { return; }
        let path = config_path();
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            std::fs::create_dir_all(path.parent().unwrap())?;
            let bytes = serde_json::to_vec_pretty(&self.settings)?;
            std::fs::write(&path, bytes)?;
            Ok(())
        })();
        match result { Ok(()) => self.dirty = false, Err(e) => self.status = format!("Could not save library: {e}") }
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
                    Ok(batch) => for track in batch { if self.known.insert(track.path.clone()) { self.settings.tracks.push(track); self.dirty = true; } },
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => { finished = true; break; }
                }
            }
        }
        if finished { self.scan = None; self.status = format!("{} tracks in your library", self.settings.tracks.len()); self.save(); self.enqueue(Vec::new()); }
    }
    fn play(&mut self, index: usize, ctx: &egui::Context, remember: bool) {
        self.play_transition(index, ctx, remember, 0.0);
    }
    fn play_transition(&mut self, index: usize, ctx: &egui::Context, remember: bool, fade: f32) {
        let Some(track) = self.settings.tracks.get(index) else { return; };
        match self.audio.load_transition(&track.path, self.settings.volume, track.seconds, fade) {
            Ok(()) => {
                if remember { if let Some(old) = self.current { if old != index { self.history.push(old); } } }
                self.session_seconds = 0.0; self.session_counted = false;
                self.current = Some(index); self.selected = Some(index); self.seek_preview = None;
                let artwork = library::cover(&track.path);
                self.artwork_accent = artwork.as_ref().and_then(artwork_color);
                self.cover = artwork.map(|img| {
                    let color = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                    ctx.load_texture("album-cover", color, egui::TextureOptions::LINEAR)
                });
                self.listen_tick = Instant::now();
                self.status.clear();
            }
            Err(e) => self.status = format!("Cannot play {}: {e}", track.title),
        }
    }
    fn effective_accent(&self) -> Accent { if self.settings.dynamic_accent { self.artwork_accent.unwrap_or(self.settings.accent) } else { self.settings.accent } }
    fn set_mini(&mut self, ctx: &egui::Context, mini: bool) {
        if mini {
            self.normal_size = ctx.input(|i| i.viewport().inner_rect.map(|r| r.size())).unwrap_or(self.normal_size);
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(Vec2::new(360.0, 200.0)));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(420.0, 240.0)));
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(Vec2::new(850.0, 540.0)));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(self.normal_size));
        }
        self.mini = mini;
        self.update_pin(ctx);
    }
    fn update_pin(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if self.mini && self.settings.mini_on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal }));
    }
    fn mini_ui(&mut self, ctx: &egui::Context, accent: Accent) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Pulse");
                if ui.checkbox(&mut self.settings.mini_on_top, "Pin").changed() { self.update_pin(ctx); self.dirty = true; }
                if ui.button("Full player").clicked() { self.set_mini(ctx, false); }
            });
            ui.horizontal(|ui| {
                if let Some(cover) = &self.cover { ui.add(egui::Image::new((cover.id(), cover.size_vec2())).fit_to_exact_size(Vec2::splat(72.0))); }
                ui.vertical(|ui| {
                    if let Some(t) = self.current.and_then(|i| self.settings.tracks.get(i)) { ui.label(RichText::new(&t.title).strong()); ui.label(&t.artist); } else { ui.label("No track selected"); }
                    ui.label(format!("{} / {}", stamp(self.audio.position()), stamp(self.audio.duration)));
                });
            });
            let mut position = self.seek_preview.unwrap_or_else(|| self.audio.position());
            let response = ui.add_enabled(self.audio.duration > 0.0, egui::Slider::new(&mut position, 0.0..=self.audio.duration.max(0.01)).show_value(false));
            if response.changed() { self.seek_preview = Some(position); }
            if response.drag_stopped() || (response.changed() && !response.dragged()) { if let Err(e) = self.audio.seek(position) { self.status = e; } self.seek_preview = None; }
            ui.horizontal(|ui| {
                if transport_icon(ui, accent, "previous", false).clicked() { self.previous(ctx); }
                if transport_icon(ui, accent, if self.audio.playing() { "pause" } else { "play" }, true).clicked() { self.toggle(ctx); }
                if transport_icon(ui, accent, "next", false).clicked() { self.next(ctx, false); }
                if ui.add(egui::Slider::new(&mut self.settings.volume, 0.0..=1.0).show_value(false)).changed() { self.audio.volume(self.settings.volume); self.dirty = true; }
            });
        });
    }
    fn favourite(&mut self, path: PathBuf) { if !self.settings.favourites.remove(&path) { self.settings.favourites.insert(path); } self.dirty = true; }
    fn remove_track(&mut self, index: usize) {
        let path = self.settings.tracks[index].path.clone();
        self.settings.tracks.remove(index); self.known.remove(&path); self.settings.listening.remove(&path);
        self.settings.favourites.remove(&path); self.queue.retain(|p| p != &path);
        for list in &mut self.settings.playlists { list.tracks.retain(|p| p != &path); }
        let adjust = |i: usize| if i == index { None } else { Some(if i > index { i-1 } else { i }) };
        if self.current == Some(index) { self.audio.stop(); self.cover = None; self.artwork_accent = None; }
        self.current = self.current.and_then(adjust); self.selected = self.selected.and_then(adjust);
        self.history = self.history.iter().copied().filter_map(adjust).collect();
        self.dirty = true;
    }
    fn ordered_indices(&self) -> Vec<usize> {
        let mut indices: Vec<usize> = (0..self.settings.tracks.len()).collect();
        let sort = self.settings.sort;
        indices.sort_by_cached_key(|&i| {
            let t = &self.settings.tracks[i];
            let artist = t.artist.to_lowercase(); let album = t.album.to_lowercase(); let title = t.title.to_lowercase();
            match sort {
                Sort::Number => (String::new(), String::new(), t.number.unwrap_or(u32::MAX) as u64, artist, album, title, i),
                Sort::Title => (title, artist, 0, album, String::new(), String::new(), i),
                Sort::Artist => (artist, album, 0, title, String::new(), String::new(), i),
                Sort::Album => (album, artist, 0, title, String::new(), String::new(), i),
                Sort::Duration => (String::new(), String::new(), (t.seconds.max(0.0)*1000.0) as u64, artist, album, title, i),
                Sort::ImportOrder => (String::new(), String::new(), i as u64, String::new(), String::new(), String::new(), i),
            }
        });
        if self.settings.descending { indices.reverse(); }
        if sort == Sort::Number { indices.sort_by_key(|&i| self.settings.tracks[i].number.is_none()); }
        indices
    }
    fn next(&mut self, ctx: &egui::Context, automatic: bool) {
        self.next_transition(ctx, automatic, 0.0);
    }
    fn next_transition(&mut self, ctx: &egui::Context, automatic: bool, fade: f32) {
        let n = self.settings.tracks.len(); if n == 0 { return; }
        if !(automatic && self.settings.repeat == Repeat::One && self.current.is_some()) {
            while let Some(path) = self.queue.pop_front() {
                if let Some(i) = self.settings.tracks.iter().position(|t| t.path == path) {
                    if automatic && fade == 0.0 { self.audio.stop(); } self.play_transition(i, ctx, true, fade); return;
                }
            }
        }
        let order = self.ordered_indices();
        let next = match self.current {
            None => order.first().copied(),
            Some(i) if automatic && self.settings.repeat == Repeat::One => Some(i),
            Some(i) if self.settings.shuffle && n > 1 => { let r = rand::random_range(0..n-1); Some(if r >= i { r+1 } else { r }) },
            Some(i) => { let pos = order.iter().position(|&j| j == i).unwrap_or(0); order.get(pos+1).copied().or_else(|| if !automatic || self.settings.repeat == Repeat::All { order.first().copied() } else { None }) },
        };
        if automatic && fade == 0.0 { self.audio.stop(); }
        if let Some(i) = next { self.play_transition(i, ctx, true, fade); }
    }
    fn previous(&mut self, ctx: &egui::Context) {
        if self.audio.position() > 3.0 { if let Err(e) = self.audio.seek(0.0) { self.status = e; } return; }
        if let Some(i) = self.history.pop().or_else(|| self.current.and_then(|i| { let order = self.ordered_indices(); let pos = order.iter().position(|&j| j == i)?; order.get(pos.saturating_sub(1)).copied() })) { self.play(i, ctx, false); }
    }
    fn toggle(&mut self, ctx: &egui::Context) { if self.audio.playing() || self.audio.loaded() && !self.audio.ended() { self.audio.toggle(); } else if let Some(i) = self.current.or(self.selected) { self.play(i, ctx, false); } else { self.next(ctx, false); } }
    fn clear(&mut self) { self.metadata = None; self.audio.stop(); self.current = None; self.selected = None; self.cover = None; self.history.clear(); self.settings.tracks.clear(); self.settings.listening.clear(); self.settings.favourites.clear(); for p in &mut self.settings.playlists { p.tracks.clear(); } self.queue.clear(); self.artwork_accent = None; self.album_covers.clear(); self.known.clear(); self.dirty = true; self.save(); self.status = "Library cleared. Your files have not been deleted.".into(); }
}
impl eframe::App for Pulse {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.settings.online_artwork && self.cover.is_none() {
            if let Some(track) = self.current.and_then(|i| self.settings.tracks.get(i)) {
                if let Some(found) = discord::player_cover(track) {
                    let img = &*found.image;
                    self.artwork_accent = artwork_color(img);
                    let color = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                    self.cover = Some(ctx.load_texture("online-album-cover", color, egui::TextureOptions::LINEAR));
                    ctx.request_repaint();
                }
            }
        }
        self.sample_listening();
        self.updates.poll();
        self.discord.publish(self.settings.discord_enabled, self.current.and_then(|i| self.settings.tracks.get(i)), self.audio.playing(), self.audio.position(), self.audio.duration);
        if self.desktop.is_none() { self.desktop = Some(desktop::Desktop::new(ctx, _frame)); }
        let tray = self.desktop.as_ref().is_some_and(|d| d.has_tray());
        let commands = self.desktop.as_ref().map(|d| d.commands()).unwrap_or_default();
        let mut restoring = false;
        for command in commands {
            use desktop::Command::*;
            let command = match command {
                Media(c) => { if !self.settings.media_controls { continue; } match c { desktop::MediaCommand::Toggle => Toggle, desktop::MediaCommand::Play => Play, desktop::MediaCommand::Pause => Pause, desktop::MediaCommand::Next => Next, desktop::MediaCommand::Previous => Previous, desktop::MediaCommand::Stop => Stop, desktop::MediaCommand::Seek(p) => Seek(p) } }, other => other
            };
            match command {
                Media(_) => unreachable!(),
                Show => { restoring = true; self.hidden = false; ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true)); ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false)); ctx.send_viewport_cmd(egui::ViewportCommand::Focus); }
                Quit => { self.quitting = true; self.save(); ctx.send_viewport_cmd(egui::ViewportCommand::Close); return; }
                Toggle => self.toggle(ctx),
                Play => { if !self.audio.playing() { self.toggle(ctx); } }
                Pause => self.audio.pause(),
                Next => self.next(ctx, false), Previous => self.previous(ctx),
                Stop => { self.audio.pause(); let _ = self.audio.seek(0.0); }
                Seek(p) => { if p.is_finite() { let _ = self.audio.seek(p.clamp(0.0,self.audio.duration.max(0.0))); } }
            }
        }
        if tray && !self.quitting {
            let close = ctx.input(|i| i.viewport().close_requested());
            let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
            if close && self.settings.close_to_tray { ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose); }
            if !restoring && ((close && self.settings.close_to_tray) || (minimized && self.settings.minimise_to_tray && !self.hidden)) {
                self.hidden = true; self.save(); ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }
        if let Some(d) = &mut self.desktop { d.publish(self.current.filter(|_| self.audio.loaded()).and_then(|i| self.settings.tracks.get(i)), self.audio.playing(), self.audio.position(), self.audio.duration, self.settings.media_controls); }
        ctx.request_repaint_after(Duration::from_millis(if self.settings.crossfade { 30 } else { 150 }));
        while let Ok((path, image)) = self.cover_rx.try_recv() {
            self.cover_jobs.remove(&path);
            let texture = image.map(|img| ctx.load_texture("album-grid", egui::ColorImage::from_rgba_unmultiplied([img.width() as usize,img.height() as usize], img.as_raw()), egui::TextureOptions::LINEAR));
            self.album_covers.insert(path, texture);
        }
        let light = self.settings.theme.light(ctx);
        let accent = self.effective_accent(); Self::apply_style(ctx, accent, light);
        let muted = if light { Color32::from_rgb(73,69,79) } else { MUTED };
        let high = ctx.style().visuals.extreme_bg_color;
        let container = ctx.style().visuals.window_fill;
        self.poll_scan();
        if let Some(rx) = &self.metadata {
            match rx.try_recv() {
                Ok(batch) => for (i,path,number) in batch { if let Some(t) = self.settings.tracks.get_mut(i) { if t.path == path { t.number = number; t.number_checked = true; self.dirty = true; } } },
                Err(TryRecvError::Disconnected) => self.metadata = None,
                Err(TryRecvError::Empty) => {},
            }
        }
        self.audio.tick_fade();
        if self.audio.ended() { self.next(ctx, true); }
        else if self.settings.crossfade && self.settings.repeat != Repeat::One {
            if let Some(fade) = self.audio.fade_due(self.settings.crossfade_seconds) {
                self.next_transition(ctx, true, fade);
            }
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect::<Vec<_>>());
        if !dropped.is_empty() { self.enqueue(dropped); }
        if !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Space)) { self.toggle(ctx); }
        if self.last_checkpoint.elapsed() >= Duration::from_secs(15) { self.save(); self.last_checkpoint = Instant::now(); }
        if self.mini {
            self.mini_ui(ctx, accent);
            if self.dirty { self.save(); }
            ctx.request_repaint_after(Duration::from_millis(if self.settings.crossfade { 30 } else { 150 }));
            return;
        }
        egui::TopBottomPanel::bottom("transport").frame(egui::Frame::new().fill(high).inner_margin(12)).exact_height(112.0).show(ctx, |ui| {
            ui.add_space(5.0);
            let total = self.audio.duration;
            ui.horizontal(|ui| {
                ui.label(RichText::new(stamp(self.seek_preview.unwrap_or_else(|| self.audio.position()))).small().color(muted));
                let mut position = self.seek_preview.unwrap_or_else(|| self.audio.position()).clamp(0.0, total.max(0.0));
                ui.spacing_mut().slider_width = (ui.available_width() - 55.0).max(60.0);
                let response = ui.add_enabled(total > 0.0, egui::Slider::new(&mut position, 0.0..=total.max(0.01)).show_value(false).trailing_fill(true));
                if response.changed() { self.seek_preview = Some(position); }
                if response.drag_stopped() || (response.changed() && !response.dragged()) { if let Err(e) = self.audio.seek(position) { self.status = format!("Seek failed: {e}"); } self.seek_preview = None; }
                ui.label(RichText::new(stamp(total)).small().color(muted));
            });
            ui.horizontal(|ui| {
                let width = ui.available_width();
                ui.allocate_ui_with_layout(Vec2::new((width-400.0).max(120.0)/2.0, 42.0), egui::Layout::top_down(egui::Align::LEFT), |ui| {
                    if let Some(t) = self.current.and_then(|i| self.settings.tracks.get(i)) {
                        ui.add(egui::Label::new(RichText::new(&t.title).strong()).truncate());
                        ui.add(egui::Label::new(RichText::new(&t.artist).small().color(muted)).truncate());
                    } else { ui.label(RichText::new("No track selected").color(muted)); }
                });
                if transport_icon(ui, accent, "shuffle", self.settings.shuffle).on_hover_text("Shuffle").clicked() { self.settings.shuffle = !self.settings.shuffle; self.dirty = true; }
                if transport_icon(ui, accent, "previous", false).on_hover_text("Previous").clicked() { self.previous(ctx); }
                if transport_icon(ui, accent, if self.audio.playing() { "pause" } else { "play" }, true).on_hover_text(if self.audio.playing() { "Pause" } else { "Play" }).clicked() { self.toggle(ctx); }
                if transport_icon(ui, accent, "next", false).on_hover_text("Next").clicked() { self.next(ctx, false); }
                let repeat_label = match self.settings.repeat { Repeat::Off => "Repeat off", Repeat::All => "Repeat all", Repeat::One => "Repeat one" };
                if transport_icon(ui, accent, if self.settings.repeat == Repeat::One { "repeat1" } else { "repeat" }, self.settings.repeat != Repeat::Off).on_hover_text(repeat_label).clicked() { self.settings.repeat = match self.settings.repeat { Repeat::Off => Repeat::All, Repeat::All => Repeat::One, Repeat::One => Repeat::Off }; self.dirty = true; }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().slider_width = 82.0;
                    if ui.add(egui::Slider::new(&mut self.settings.volume, 0.0..=1.0).show_value(false)).on_hover_text("Volume").changed() { self.audio.volume(self.settings.volume); self.dirty = true; }
                    ui.label(RichText::new(format!("{}%", (self.settings.volume*100.0).round() as i32)).small().color(muted));
                });
            });
            if !self.status.is_empty() { ui.label(RichText::new(self.status.as_str()).small().color(muted)); }
        });
        egui::SidePanel::left("sidebar").frame(egui::Frame::new().fill(container).inner_margin(12)).exact_width(190.0).resizable(false).show(ctx, |ui| {
            ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                ui.label(RichText::new(env!("CARGO_PKG_VERSION")).small().color(muted));
                ui.separator();
                egui::ScrollArea::vertical().id_salt("sidebar_scroll").auto_shrink([false, false]).show(ui, |ui| {
                    ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
            ui.add_space(6.0); ui.label(RichText::new("Pulse").size(26.0)); ui.add_space(6.0);
            if ui.button("Mini-player").clicked() { self.set_mini(ctx, true); }
            ui.label(RichText::new("Library").small().color(muted));
            for (page, label) in [(Page::Songs,"All songs"), (Page::Artists,"Artists"), (Page::Albums,"Albums"), (Page::Favourites,"Favourites"), (Page::Playlists,"Playlists"), (Page::Queue,"Queue"), (Page::Recent,"Recently played"), (Page::MostPlayed,"Most played"), (Page::Added,"Recently added"), (Page::Statistics,"Statistics"), (Page::Settings,"Settings")] {
                if ui.add_sized([ui.available_width(), 30.0], egui::Button::new(RichText::new(label).color(if self.page == page { accent.color() } else { muted })).fill(if self.page == page { accent.selected() } else { Color32::TRANSPARENT }).frame(true)).clicked() { self.page = page; self.playlist = None; self.playlist_name.clear(); self.group = None; self.search.clear(); }
            }
            ui.add_space(4.0); ui.separator();
            if ui.add(egui::Button::new(RichText::new("+ Add folder").color(accent.on_primary())).fill(accent.color())).clicked() { if let Some(path) = rfd::FileDialog::new().pick_folder() { self.enqueue(vec![path]); } }
            if ui.add(egui::Button::new(RichText::new("+ Add files").color(accent.color())).fill(high)).clicked() { if let Some(paths) = rfd::FileDialog::new().add_filter("Music", &["mp3","flac","wav","ogg","m4a","aac","mp4","aiff","aif"]).pick_files() { self.enqueue(paths); } }

                if matches!(&self.updates, updates::State::Available(_)) && ui.button("Update available").clicked() { self.page = Page::Settings; self.group = None; }
                ui.add_enabled_ui(self.scan.is_none(), |ui| { ui.menu_button("Library actions", |ui| { if ui.button("Clear library (keep files)").clicked() { self.clear(); ui.close_menu(); } }); });
                    });
                });
            });
        });
        egui::SidePanel::right("now_playing").frame(egui::Frame::new().fill(container).inner_margin(12)).exact_width(230.0).resizable(false).show(ctx, |ui| {
            ui.add_space(12.0); ui.label(RichText::new("Now playing").size(18.0)); ui.add_space(12.0);
            if let Some(cover) = &self.cover { let size = cover.size_vec2(); let factor = (198.0 / size.x).min(198.0 / size.y); ui.add(egui::Image::new((cover.id(), size)).fit_to_exact_size(size*factor)); }
            else { let (rect, _) = ui.allocate_exact_size(Vec2::splat(198.0), egui::Sense::hover()); ui.painter().rect_filled(rect, 16.0, high); ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "♪", egui::FontId::proportional(54.0), muted); }
            if let Some(track) = self.current.and_then(|i| self.settings.tracks.get(i)) { ui.add_space(12.0); ui.label(RichText::new(track.title.as_str()).size(22.0)); ui.label(RichText::new(track.artist.as_str()).color(muted)); ui.label(&track.album); ui.separator(); ui.label(RichText::new(track.path.extension().unwrap_or_default().to_string_lossy().to_uppercase()).color(accent.color())); }
            else { ui.heading("Nothing playing"); ui.label(RichText::new("Choose a song to begin.").color(muted)); }
            if let Some(path) = self.current.and_then(|i| self.settings.tracks.get(i)).map(|t| t.path.clone()) {
                if ui.button(if self.settings.favourites.contains(&path) { "♥ Favourited" } else { "♡ Favourite" }).clicked() { self.favourite(path); }
            }
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(10.0);
            if self.page == Page::Settings {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading(RichText::new("Settings").size(32.0));
                    ui.add_space(12.0);
                    ui.heading("Album artwork");
                    if ui.checkbox(&mut self.settings.online_artwork, "Automatically find missing album artwork").changed() { self.dirty = true; }
                    ui.label("Searches public music catalogues using song metadata. Local artwork takes priority; music files are not modified.");
                    ui.separator();
                    ui.heading("Discord Rich Presence");
                    if ui.checkbox(&mut self.settings.discord_enabled, "Share current song with Discord").changed() { self.dirty = true; }
                    ui.label(self.discord.status());
                    ui.label("Shares song, artist and album while playing. Searches public music catalogues for cover art using song metadata. Pausing clears presence. Requires Discord desktop.");
                    ui.separator();
                    ui.heading("Playback transitions");
                    if ui.checkbox(&mut self.settings.crossfade, "Enable crossfade").changed() {
                        if !self.settings.crossfade { self.audio.cancel_fade(); }
                        self.dirty = true;
                    }
                    if ui.add_enabled(self.settings.crossfade, egui::Slider::new(&mut self.settings.crossfade_seconds, 1.0..=12.0).step_by(1.0).suffix(" s").text("Crossfade duration")).changed() { self.dirty = true; }
                    ui.label("Automatic transitions only. Short tracks and Repeat One use normal playback.");
                    ui.separator();
                    ui.heading("Audio equaliser");
                    let old_eq = self.settings.equalizer;
                    ui.checkbox(&mut self.settings.equalizer.enabled, "Enable equaliser");
                    let preset = equalizer::PRESETS.iter().find(|(_, bands)| *bands == self.settings.equalizer.bands).map(|(name, _)| *name).unwrap_or("Custom");
                    egui::ComboBox::from_id_salt("eq-preset").selected_text(preset).show_ui(ui, |ui| {
                        for (name, bands) in equalizer::PRESETS {
                            if ui.selectable_label(preset == name, name).clicked() { self.settings.equalizer.bands = bands; }
                        }
                    });
                    ui.add_enabled_ui(self.settings.equalizer.enabled, |ui| {
                        for (i, label) in equalizer::LABELS.iter().enumerate() {
                            ui.add(egui::Slider::new(&mut self.settings.equalizer.bands[i], -12.0..=12.0).step_by(0.5).suffix(" dB").text(*label));
                        }
                    });
                    if ui.button("Reset to flat").clicked() { self.settings.equalizer.bands = [0.0; 10]; }
                    ui.label("Automatic headroom reduces volume when boosting frequencies.");
                    if old_eq != self.settings.equalizer { self.audio.equalizer.set(self.settings.equalizer); self.dirty = true; }
                    ui.separator();
                    ui.heading("Updates");
                    if ui.checkbox(&mut self.settings.auto_check_updates, "Check for updates on startup").changed() { self.dirty = true; }
                    self.updates.ui(ui);
                    ui.separator();
                    ui.heading("Appearance");
                    let old_theme = self.settings.theme;
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.settings.theme, Theme::Dark, "Dark");
                        ui.selectable_value(&mut self.settings.theme, Theme::Light, "Light");
                        ui.selectable_value(&mut self.settings.theme, Theme::System, "System");
                    });
                    if old_theme != self.settings.theme { self.dirty = true; ctx.request_repaint(); }
                    if ui.checkbox(&mut self.settings.restore_playback, "Restore last track, position and queue").changed() { self.dirty = true; }
                    if ui.checkbox(&mut self.settings.mini_on_top, "Keep mini-player above other windows").changed() { self.dirty = true; }
                    ui.separator(); ui.heading("Desktop integration");
                    if ui.checkbox(&mut self.settings.media_controls, "Enable system media controls").changed() { self.dirty = true; }
                    if ui.checkbox(&mut self.settings.auto_resume, "Automatically resume playback on startup").changed() { self.dirty = true; }
                    if ui.add_enabled(tray, egui::Checkbox::new(&mut self.settings.close_to_tray, "Close to system tray")).changed() { self.dirty = true; }
                    if ui.add_enabled(tray, egui::Checkbox::new(&mut self.settings.minimise_to_tray, "Minimise to system tray")).changed() { self.dirty = true; }
                    if let Some(d) = &self.desktop {
                        ui.collapsing("Media integration diagnostics", |ui| {
                            ui.label(if cfg!(windows) { "Backend: Native Windows SMTC" } else { "Backend: Souvlaki" });
                            ui.label(d.media_error.as_deref().unwrap_or("No media API errors reported"));
                            if let Some(e) = &d.tray_error { ui.label(format!("System tray: {e}")); }
                            if ui.button("Copy diagnostics").clicked() { ui.ctx().copy_text(format!("Media: {:?}\nTray: {:?}", d.media_error, d.tray_error)); }
                        });
                    }
                    ui.separator(); ui.label("Material 3 accent colour");
                    if ui.checkbox(&mut self.settings.dynamic_accent, "Use album artwork colours").changed() { self.dirty = true; ctx.request_repaint(); }
                    ui.horizontal_wrapped(|ui| {
                        for choice in Accent::ALL {
                            let label = choice.label();
                            if ui.add(egui::Button::new(RichText::new(label).color(choice.on_primary())).fill(choice.color())).clicked() {
                                self.settings.accent = choice; self.settings.dynamic_accent = false; Self::apply_style(ctx, choice, light); self.dirty = true; ctx.request_repaint();
                            }
                        }
                    });
                    ui.separator(); ui.heading("Listening statistics");
                    if self.reset_stats {
                        ui.label("Permanently reset all listening history and play counts?");
                        ui.horizontal(|ui| {
                            if ui.button("Confirm reset").clicked() {
                                self.settings.listening.clear(); self.session_seconds = 0.0; self.session_counted = false;
                                self.listen_tick = Instant::now(); self.reset_stats = false; self.dirty = true;
                            }
                            if ui.button("Cancel").clicked() { self.reset_stats = false; }
                        });
                    } else if ui.button("Reset listening statistics").clicked() { self.reset_stats = true; }
                    ui.separator(); ui.heading("Library");
                    let old = (self.settings.sort, self.settings.descending);
                    egui::ComboBox::from_id_salt("library-sort").selected_text(self.settings.sort.label()).show_ui(ui, |ui| {
                        for sort in Sort::ALL { ui.selectable_value(&mut self.settings.sort, sort, sort.label()); }
                    });
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.settings.descending, false, "Ascending");
                        ui.selectable_value(&mut self.settings.descending, true, "Descending");
                    });
                    if old != (self.settings.sort, self.settings.descending) { self.dirty = true; }
                    ui.label("Sorting also controls sequential playback. Track numbers come from audio tags; unnumbered tracks appear last.");
                    if ui.button("Reset appearance and sorting").clicked() {
                        self.settings.accent = Accent::default(); self.settings.dynamic_accent = false; self.settings.sort = Sort::default(); self.settings.descending = false;
                        Self::apply_style(ctx, self.settings.accent, light); self.dirty = true; ctx.request_repaint();
                    }
                });
                return;
            }
            if self.page == Page::Statistics {
                ui.heading("Listening statistics");
                let mut artists = HashMap::<&str, f64>::new();
                let mut albums = HashMap::<(&str, &str), f64>::new();
                let mut tracks = Vec::new();
                let mut seconds = 0.0;
                let mut plays = 0u64;
                for t in &self.settings.tracks {
                    if let Some(st) = self.settings.listening.get(&t.path) {
                        seconds += st.seconds; plays = plays.saturating_add(st.plays);
                        if st.seconds > 0.0 {
                            *artists.entry(t.artist.as_str()).or_default() += st.seconds;
                            *albums.entry((t.artist.as_str(), t.album.as_str())).or_default() += st.seconds;
                            tracks.push((t, st));
                        }
                    }
                }
                ui.label(format!("Listening time: {}", stamp(seconds as f32)));
                ui.label(format!("Qualified plays: {plays}"));
                ui.label("Plays count after 30 seconds or half a short track (minimum one second). Statistics cover your current library.");
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let mut artists: Vec<_> = artists.into_iter().collect();
                    artists.sort_by(|a,b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
                    ui.heading("Top artists");
                    for (name, time) in artists.into_iter().take(10) { ui.label(format!("{name} — {}", stamp(time as f32))); }
                    let mut albums: Vec<_> = albums.into_iter().collect();
                    albums.sort_by(|a,b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
                    ui.heading("Top albums");
                    for ((artist, album), time) in albums.into_iter().take(10) { ui.label(format!("{album} — {artist} · {}", stamp(time as f32))); }
                    tracks.sort_by(|a,b| b.1.seconds.total_cmp(&a.1.seconds));
                    ui.heading("Top tracks");
                    for (t, st) in tracks.into_iter().take(10) { ui.label(format!("{} — {} · {}", t.title, t.artist, stamp(st.seconds as f32))); }
                });
                return;
            }
            if self.page == Page::Queue {
                ui.heading("Playback queue");
                if ui.button("Clear queue").clicked() { self.queue.clear(); }
                let mut action = None;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (i,path) in self.queue.iter().enumerate() {
                        ui.push_id(i, |ui| { ui.horizontal(|ui| {
                            if ui.add_enabled(i>0, egui::Button::new("↑")).clicked() { action = Some((i,0)); }
                            if ui.add_enabled(i+1<self.queue.len(), egui::Button::new("↓")).clicked() { action = Some((i,1)); }
                            if ui.button("Remove").clicked() { action = Some((i,2)); }
                            if let Some(t) = self.settings.tracks.iter().find(|t| &t.path == path) { ui.label(&t.title); }
                        }); });
                    }
                });
                if let Some((i,op)) = action { match op { 0 => self.queue.swap(i,i-1), 1 => self.queue.swap(i,i+1), _ => { self.queue.remove(i); } } }
                if self.queue.is_empty() { ui.label("Queue is empty. Right-click a song to add it."); }
                return;
            }
            if self.page == Page::Playlists {
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut self.playlist_name);
                    let name = self.playlist_name.trim().to_owned();
                    if let Some(i) = self.playlist {
                        if ui.button("Rename").clicked() && !name.is_empty() { self.settings.playlists[i].name = name.clone(); self.dirty = true; }
                        if ui.button("Delete playlist").clicked() { self.settings.playlists.remove(i); self.playlist = None; self.playlist_name.clear(); self.dirty = true; }
                        if ui.button("Back").clicked() { self.playlist = None; self.playlist_name.clear(); }
                    } else if ui.button("Create playlist").clicked() && !name.is_empty() {
                        self.settings.playlists.push(Playlist { name, tracks: Vec::new() }); self.playlist_name.clear(); self.dirty = true;
                    }
                });
                if self.playlist.is_none() {
                    egui::ScrollArea::vertical().show(ui, |ui| { for (i,p) in self.settings.playlists.iter().enumerate() { if ui.button(format!("{} · {} tracks",p.name,p.tracks.len())).clicked() { self.playlist = Some(i); self.playlist_name = p.name.clone(); } } });
                    return;
                }
                if ui.button("Queue playlist").clicked() { self.queue.extend(self.settings.playlists[self.playlist.unwrap()].tracks.iter().cloned()); }
            }
            let title = self.group.clone().unwrap_or_else(|| match self.page { Page::Songs => "All songs", Page::Artists => "Artists", Page::Albums => "Albums", Page::Settings => "Settings", Page::Favourites => "Favourites", Page::Playlists => "Playlist", Page::Queue => "Queue", Page::Recent => "Recently played", Page::MostPlayed => "Most played", Page::Added => "Recently added", Page::Statistics => "Statistics" }.into());
            ui.heading(RichText::new(title).size(32.0));
            ui.label(RichText::new(format!("{} tracks in your library", self.settings.tracks.len())).color(muted));
            ui.add_space(8.0);
            ui.add_sized([ui.available_width(), 42.0], egui::TextEdit::singleline(&mut self.search).hint_text("Search songs, artists or albums...").desired_width(f32::INFINITY));
            ui.add_space(8.0);
            if self.group.is_some() && ui.button("< Back").clicked() { self.group = None; self.search.clear(); }
            ui.separator();
            if self.settings.tracks.is_empty() { ui.add_space(40.0); ui.vertical_centered(|ui| { ui.heading("No music in your library"); ui.label("Import a music folder or drop some audio files."); }); return; }
            let q = self.search.to_lowercase();
            if self.page == Page::Albums && self.group.is_none() {
                let mut albums = std::collections::BTreeMap::new();
                for t in &self.settings.tracks { if format!("{} {}",t.album,t.artist).to_lowercase().contains(&q) { albums.entry(t.album.clone()).or_insert(t.path.clone()); } }
                egui::ScrollArea::vertical().show(ui, |ui| { ui.horizontal_wrapped(|ui| {
                    for (name,path) in albums { ui.push_id(&name, |ui| { ui.vertical(|ui| {
                        ui.set_width(132.0);
                        if !self.album_covers.contains_key(&path) && self.cover_jobs.len() < 4 && self.cover_jobs.insert(path.clone()) {
                            let tx = self.cover_tx.clone(); let path = path.clone(); let ctx = ctx.clone();
                            std::thread::spawn(move || { let image = library::cover(&path).map(|im| image::imageops::thumbnail(&im,128,128)); let _ = tx.send((path,image)); ctx.request_repaint(); });
                        }
                        let (rect,response) = ui.allocate_exact_size(Vec2::splat(128.0),egui::Sense::click());
                        ui.painter().rect_filled(rect,12.0,high);
                        if let Some(Some(tex)) = self.album_covers.get(&path) { ui.painter().image(tex.id(),rect,egui::Rect::from_min_max(egui::pos2(0.0,0.0),egui::pos2(1.0,1.0)),Color32::WHITE); } else { ui.painter().text(rect.center(),egui::Align2::CENTER_CENTER,"♪",egui::FontId::proportional(32.0),muted); }
                        if response.clicked() || ui.add(egui::Label::new(&name).truncate().sense(egui::Sense::click())).clicked() { self.group = Some(name.clone()); self.search.clear(); }
                    }); }); }
                }); });
                return;
            }
            if self.page == Page::Artists && self.group.is_none() {
                let mut groups = std::collections::BTreeMap::<String, usize>::new();
                for t in &self.settings.tracks { let name = if self.page == Page::Artists { &t.artist } else { &t.album }; if name.to_lowercase().contains(&q) { *groups.entry(name.clone()).or_default() += 1; } }
                egui::ScrollArea::vertical().show(ui, |ui| { for (name, count) in groups { if ui.button(format!("{name}  ·  {count} tracks")).clicked() { self.group = Some(name); self.search.clear(); } } });
                return;
            }
            let mut indices: Vec<_> = self.ordered_indices().into_iter().filter(|&i| {
                let t = &self.settings.tracks[i];
                let matches_group = self.group.as_ref().map_or(true, |g| if self.page == Page::Artists { &t.artist == g } else { &t.album == g });
                let included = match self.page { Page::Recent | Page::MostPlayed => self.settings.listening.get(&t.path).is_some_and(|s| s.plays > 0), Page::Favourites => self.settings.favourites.contains(&t.path), Page::Playlists => self.playlist.is_some_and(|i| self.settings.playlists[i].tracks.contains(&t.path)), _ => true };
                included && matches_group && (q.is_empty() || [&t.title, &t.artist, &t.album].iter().any(|s| s.to_lowercase().contains(&q)))
            }).collect();
            match self.page {
                Page::Recent => indices.sort_by_key(|&i| std::cmp::Reverse(self.settings.listening[&self.settings.tracks[i].path].last_played)),
                Page::MostPlayed => indices.sort_by_key(|&i| std::cmp::Reverse(self.settings.listening[&self.settings.tracks[i].path].plays)),
                Page::Added => indices.sort_by_key(|&i| std::cmp::Reverse(i)),
                _ => {}
            }
            if indices.is_empty() { ui.label("No matching tracks yet."); }
            if matches!(self.page, Page::Recent | Page::MostPlayed | Page::Added) && ui.button("Queue these tracks").clicked() {
                self.queue.extend(indices.iter().map(|&i| self.settings.tracks[i].path.clone()));
            }
            let mut play = None; let mut remove = None;
            let width = ui.available_width().max(180.0);
            let cols = [30.0, (width-96.0)*0.44, (width-96.0)*0.28, (width-96.0)*0.28, 48.0];
            let draw_columns = |ui: &mut egui::Ui, rect: egui::Rect, values: [&str; 5], color: Color32, header: bool| {
                let mut x = rect.left();
                for (j, value) in values.iter().enumerate() {
                    let cell = egui::Rect::from_min_size(egui::pos2(x+5.0, rect.top()), Vec2::new((cols[j]-10.0).max(1.0), rect.height()));
                    let painter = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
                    let font = egui::FontId::proportional(if header { 12.0 } else { 13.0 });
                    painter.text(cell.left_center(), egui::Align2::LEFT_CENTER, value, font, if header || j == 4 { muted } else { color });
                    x += cols[j];
                }
            };
            let (header, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), egui::Sense::hover());
            draw_columns(ui, header, ["#", "Title", "Artist", "Album", if self.page == Page::MostPlayed { "Plays" } else { "Time" }], muted, true);
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false,false]).show_rows(ui, 42.0, indices.len(), |ui, rows| {
                for row in rows {
                    let i = indices[row]; let t = &self.settings.tracks[i];
                    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 42.0), egui::Sense::click());
                    if self.selected == Some(i) || response.hovered() { ui.painter().rect_filled(rect, 12.0, if self.selected == Some(i) { accent.selected() } else { high }); }
                    let number = if self.current == Some(i) { if self.audio.playing() { "II".to_owned() } else { ">".to_owned() } } else { t.number.map(|n| n.to_string()).unwrap_or_else(|| "—".into()) };
                    let duration = if self.page == Page::MostPlayed { self.settings.listening.get(&t.path).map_or(0, |s| s.plays).to_string() } else { stamp(t.seconds) };
                    let color = if self.current == Some(i) || self.selected == Some(i) { if self.selected == Some(i) || !light { accent.color() } else { accent.on_primary() } } else { ui.visuals().text_color() };
                    draw_columns(ui, rect, [&number, &t.title, &t.artist, &t.album, &duration], color, false);
                    if response.clicked() { self.selected = Some(i); if response.interact_pointer_pos().map_or(false, |p| p.x < rect.left()+30.0) { play = Some(i); } }
                    if response.double_clicked() { play = Some(i); }
                    let path = t.path.clone();
                    response.context_menu(|ui| {
                        if ui.button("Play now").clicked() { play = Some(i); ui.close_menu(); }
                        if ui.button("Play next").clicked() { self.queue.push_front(path.clone()); ui.close_menu(); }
                        if ui.button("Add to queue").clicked() { self.queue.push_back(path.clone()); ui.close_menu(); }
                        if ui.button(if self.settings.favourites.contains(&path) { "Remove favourite" } else { "Add favourite" }).clicked() { self.favourite(path.clone()); ui.close_menu(); }
                        ui.menu_button("Add to playlist", |ui| { for p in &mut self.settings.playlists { if ui.button(&p.name).clicked() { if !p.tracks.contains(&path) { p.tracks.push(path.clone()); self.dirty = true; } ui.close_menu(); } } });
                        if let Some(j) = self.playlist { if ui.button("Remove from playlist").clicked() { self.settings.playlists[j].tracks.retain(|p| p != &path); self.dirty = true; ui.close_menu(); } }
                        if ui.button("Open file location").clicked() { if let Some(parent) = path.parent() { let command = if cfg!(windows) { "explorer" } else if cfg!(target_os="macos") { "open" } else { "xdg-open" }; if let Err(e) = std::process::Command::new(command).arg(parent).spawn() { self.status = e.to_string(); } } ui.close_menu(); }
                        if ui.button("Remove from library (keep file)").clicked() { remove = Some(i); ui.close_menu(); }
                    });
                }
            });
            if let Some(i) = remove { self.remove_track(i); } else if let Some(i) = play { if self.current == Some(i) && self.audio.playing() { self.audio.toggle(); } else { self.play(i, ctx, true); } }
        });
        if self.dirty && self.scan.is_none() && !ctx.input(|i| i.pointer.any_down()) { self.save(); }
        if self.metadata.is_some() || self.scan.is_some() || self.audio.loaded() { ctx.request_repaint_after(Duration::from_millis(if self.settings.crossfade { 30 } else { 150 })); }
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) { self.save(); }
}
fn artwork_color(img: &image::RgbaImage) -> Option<Accent> {
    let mut bins = [(0u64,0u64,0u64,0u64); 64];
    for p in img.pixels().step_by(8) { let [r,g,b,a] = p.0; if a < 128 { continue; } let hi = r.max(g).max(b); let lo = r.min(g).min(b); if hi-lo < 30 || hi < 45 { continue; }
        let bin = &mut bins[(r as usize/64)*16+(g as usize/64)*4+b as usize/64]; bin.0+=1; bin.1+=r as u64; bin.2+=g as u64; bin.3+=b as u64;
    }
    let &(n,r,g,b) = bins.iter().max_by_key(|v| v.0)?; if n==0 { return None; }
    let lift = |v:u64| (v/n*55/100+110) as u8;
    Some(Accent::Custom([lift(r),lift(g),lift(b)]))
}
fn transport_icon(ui: &mut egui::Ui, accent: Accent, kind: &str, active: bool) -> egui::Response {
    let main = kind == "play" || kind == "pause";
    let (r, response) = ui.allocate_exact_size(Vec2::splat(if main { 48.0 } else { 36.0 }), egui::Sense::click());
    let p = ui.painter(); let c = r.center();
    if main { p.circle_filled(c, 23.0, if response.hovered() { accent.color().gamma_multiply(0.9) } else { accent.color() }); }
    else if active || response.hovered() { p.rect_filled(r, 16.0, if active { accent.selected() } else { CONTAINER }); }
    let color = if main { accent.on_primary() } else if active { accent.color() } else { ui.visuals().widgets.inactive.fg_stroke.color };
    let pt = |x: f32, y: f32| c + Vec2::new(x,y);
    let line = |a: (f32,f32), b: (f32,f32)| { p.line_segment([pt(a.0,a.1),pt(b.0,b.1)], egui::Stroke::new(1.8_f32,color)); };
    let triangle = |dir: f32, offset: f32| { p.add(egui::Shape::convex_polygon(vec![pt(offset-5.0*dir,-7.0),pt(offset-5.0*dir,7.0),pt(offset+6.0*dir,0.0)],color,egui::Stroke::NONE)); };
    match kind {
        "play" => triangle(1.0,1.0),
        "pause" => { for x in [-4.0,4.0] { p.rect_filled(egui::Rect::from_center_size(pt(x,0.0),Vec2::new(3.5,14.0)),0.0,color); } },
        "previous" => { triangle(-1.0,1.0); line((-7.0,-7.0),(-7.0,7.0)); },
        "next" => { triangle(1.0,-1.0); line((7.0,-7.0),(7.0,7.0)); },
        "shuffle" => { line((-9.0,-6.0),(-5.0,-6.0)); line((-5.0,-6.0),(5.0,6.0)); line((5.0,6.0),(9.0,6.0)); line((-9.0,6.0),(-5.0,6.0)); line((-5.0,6.0),(5.0,-6.0)); line((5.0,-6.0),(9.0,-6.0)); for y in [-6.0,6.0] { line((5.0,y-3.0),(9.0,y)); line((5.0,y+3.0),(9.0,y)); } },
        _ => { line((-8.0,0.0),(-8.0,-6.0)); line((-8.0,-6.0),(8.0,-6.0)); line((8.0,-6.0),(5.0,-9.0)); line((8.0,-6.0),(5.0,-3.0)); line((8.0,0.0),(8.0,6.0)); line((8.0,6.0),(-8.0,6.0)); line((-8.0,6.0),(-5.0,3.0)); line((-8.0,6.0),(-5.0,9.0)); if kind == "repeat1" { p.text(c,egui::Align2::CENTER_CENTER,"1",egui::FontId::proportional(9.0),color); } },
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
        std::env::set_var("GDK_BACKEND", "x11");
    }
}
fn main() -> eframe::Result<()> {
    #[cfg(target_os = "linux")]
    configure_linux_backend();
    desktop::register_app_identity();
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_icon(egui::IconData { rgba: desktop::icon_rgba(), width: 64, height: 64 }).with_inner_size([1280.0, 820.0]).with_min_inner_size([850.0, 540.0]), ..Default::default() };
    eframe::run_native("Pulse Music", options, Box::new(|cc| Ok(Box::new(Pulse::new(cc)))))
}
