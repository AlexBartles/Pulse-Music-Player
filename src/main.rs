#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod audio;
mod library;

use audio::Audio;
use library::Track;
use eframe::egui::{self, Color32, RichText, Vec2, TextureHandle};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::PathBuf, sync::mpsc::{self, Receiver, TryRecvError}, time::Duration};

const ACCENT: Color32 = Color32::from_rgb(208, 188, 255);
const MUTED: Color32 = Color32::from_rgb(202, 196, 208);

const SURFACE: Color32 = Color32::from_rgb(20, 18, 24);
const CONTAINER: Color32 = Color32::from_rgb(33, 31, 38);
const HIGH: Color32 = Color32::from_rgb(43, 41, 48);
const SELECTED: Color32 = Color32::from_rgb(74, 68, 88);
const ON_SELECTED: Color32 = Color32::from_rgb(232, 222, 248);
const ON_PRIMARY: Color32 = Color32::from_rgb(56, 30, 114);

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
enum Repeat { #[default] Off, All, One }
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Settings { tracks: Vec<Track>, volume: f32, shuffle: bool, repeat: Repeat }
impl Default for Settings { fn default() -> Self { Self { tracks: Vec::new(), volume: 0.65, shuffle: false, repeat: Repeat::Off } } }
fn config_path() -> PathBuf { dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("Pulse").join("library.json") }
fn stamp(seconds: f32) -> String { let s = seconds.max(0.0) as u64; if s >= 3600 { format!("{}:{:02}:{:02}", s/3600, s/60%60, s%60) } else { format!("{}:{:02}", s/60, s%60) } }
#[derive(PartialEq, Clone)]
enum Page { Songs, Artists, Albums }
struct Pulse {
    settings: Settings, audio: Audio, current: Option<usize>, selected: Option<usize>,
    cover: Option<TextureHandle>, search: String, page: Page, group: Option<String>,
    scan: Option<Receiver<Vec<Track>>>, pending: Vec<PathBuf>, known: HashSet<PathBuf>,
    status: String, history: Vec<usize>, seek_preview: Option<f32>, dirty: bool,
}
impl Pulse {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut style = (*cc.egui_ctx.style()).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = SURFACE;
        style.visuals.window_fill = CONTAINER;
        style.visuals.extreme_bg_color = HIGH;
        style.visuals.faint_bg_color = CONTAINER;
        style.visuals.widgets.inactive.bg_fill = HIGH;
        style.visuals.widgets.hovered.bg_fill = SELECTED;
        style.visuals.widgets.active.bg_fill = SELECTED;
        style.visuals.selection.bg_fill = SELECTED;
        style.visuals.selection.stroke.color = ON_SELECTED;
        style.visuals.override_text_color = Some(Color32::from_rgb(230, 225, 229));
        style.visuals.widgets.active.fg_stroke.color = ACCENT;
        style.visuals.widgets.hovered.fg_stroke.color = ON_SELECTED;
        style.visuals.widgets.inactive.fg_stroke.color = MUTED;
        for w in [&mut style.visuals.widgets.noninteractive, &mut style.visuals.widgets.inactive, &mut style.visuals.widgets.hovered, &mut style.visuals.widgets.active, &mut style.visuals.widgets.open] {
            w.corner_radius = egui::CornerRadius::same(16);
            w.bg_stroke = egui::Stroke::NONE;
        }
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(16.0, 8.0);
        cc.egui_ctx.set_style(style);
        let mut settings: Settings = std::fs::read(config_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        settings.volume = settings.volume.clamp(0.0, 1.0);
        let known = settings.tracks.iter().map(|t| t.path.clone()).collect();
        let mut app = Self { settings, audio: Audio::new(), current: None, selected: None, cover: None, search: String::new(), page: Page::Songs, group: None, scan: None, pending: Vec::new(), known, status: String::new(), history: Vec::new(), seek_preview: None, dirty: false };
        app.enqueue(std::env::args_os().skip(1).map(PathBuf::from).collect());
        app
    }
    fn save(&mut self) {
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
        let Some(track) = self.settings.tracks.get(index) else { return; };
        match self.audio.load(&track.path, self.settings.volume, track.seconds) {
            Ok(()) => {
                if remember { if let Some(old) = self.current { if old != index { self.history.push(old); } } }
                self.current = Some(index); self.selected = Some(index); self.seek_preview = None;
                self.cover = library::cover(&track.path).map(|img| {
                    let color = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                    ctx.load_texture("album-cover", color, egui::TextureOptions::LINEAR)
                });
                self.status.clear();
            }
            Err(e) => self.status = format!("Cannot play {}: {e}", track.title),
        }
    }
    fn ordered_indices(&self) -> Vec<usize> {
        let mut indices: Vec<usize> = (0..self.settings.tracks.len()).collect();
        indices.sort_by_cached_key(|&i| { let t = &self.settings.tracks[i]; (t.artist.to_lowercase(), t.album.to_lowercase(), t.title.to_lowercase()) });
        indices
    }
    fn next(&mut self, ctx: &egui::Context, automatic: bool) {
        let n = self.settings.tracks.len(); if n == 0 { return; }
        let order = self.ordered_indices();
        let next = match self.current {
            None => order.first().copied(),
            Some(i) if automatic && self.settings.repeat == Repeat::One => Some(i),
            Some(i) if self.settings.shuffle && n > 1 => { let r = rand::random_range(0..n-1); Some(if r >= i { r+1 } else { r }) },
            Some(i) => { let pos = order.iter().position(|&j| j == i).unwrap_or(0); order.get(pos+1).copied().or_else(|| if !automatic || self.settings.repeat == Repeat::All { order.first().copied() } else { None }) },
        };
        if automatic { self.audio.stop(); }
        if let Some(i) = next { self.play(i, ctx, true); }
    }
    fn previous(&mut self, ctx: &egui::Context) {
        if self.audio.position() > 3.0 { if let Err(e) = self.audio.seek(0.0) { self.status = e; } return; }
        if let Some(i) = self.history.pop().or_else(|| self.current.and_then(|i| { let order = self.ordered_indices(); let pos = order.iter().position(|&j| j == i)?; order.get(pos.saturating_sub(1)).copied() })) { self.play(i, ctx, false); }
    }
    fn toggle(&mut self, ctx: &egui::Context) { if self.audio.playing() || self.audio.loaded() && !self.audio.ended() { self.audio.toggle(); } else if let Some(i) = self.current.or(self.selected) { self.play(i, ctx, false); } else { self.next(ctx, false); } }
    fn clear(&mut self) { self.audio.stop(); self.current = None; self.selected = None; self.cover = None; self.history.clear(); self.settings.tracks.clear(); self.known.clear(); self.dirty = true; self.save(); self.status = "Library cleared. Your files have not been deleted.".into(); }
}
impl eframe::App for Pulse {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_scan();
        if self.audio.ended() { self.next(ctx, true); }
        let dropped = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect::<Vec<_>>());
        if !dropped.is_empty() { self.enqueue(dropped); }
        if !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Space)) { self.toggle(ctx); }
        egui::TopBottomPanel::bottom("transport").frame(egui::Frame::new().fill(HIGH).inner_margin(12)).exact_height(112.0).show(ctx, |ui| {
            ui.add_space(5.0);
            let total = self.audio.duration;
            ui.horizontal(|ui| {
                ui.label(RichText::new(stamp(self.seek_preview.unwrap_or_else(|| self.audio.position()))).small().color(MUTED));
                let mut position = self.seek_preview.unwrap_or_else(|| self.audio.position()).clamp(0.0, total.max(0.0));
                ui.spacing_mut().slider_width = (ui.available_width() - 55.0).max(60.0);
                let response = ui.add_enabled(total > 0.0, egui::Slider::new(&mut position, 0.0..=total.max(0.01)).show_value(false).trailing_fill(true));
                if response.changed() { self.seek_preview = Some(position); }
                if response.drag_stopped() || (response.changed() && !response.dragged()) { if let Err(e) = self.audio.seek(position) { self.status = format!("Seek failed: {e}"); } self.seek_preview = None; }
                ui.label(RichText::new(stamp(total)).small().color(MUTED));
            });
            ui.horizontal(|ui| {
                let width = ui.available_width();
                ui.allocate_ui_with_layout(Vec2::new((width-400.0).max(120.0)/2.0, 42.0), egui::Layout::top_down(egui::Align::LEFT), |ui| {
                    if let Some(t) = self.current.and_then(|i| self.settings.tracks.get(i)) {
                        ui.add(egui::Label::new(RichText::new(&t.title).strong()).truncate());
                        ui.add(egui::Label::new(RichText::new(&t.artist).small().color(MUTED)).truncate());
                    } else { ui.label(RichText::new("No track selected").color(MUTED)); }
                });
                if transport_icon(ui, "shuffle", self.settings.shuffle).on_hover_text("Shuffle").clicked() { self.settings.shuffle = !self.settings.shuffle; self.dirty = true; }
                if transport_icon(ui, "previous", false).on_hover_text("Previous").clicked() { self.previous(ctx); }
                if transport_icon(ui, if self.audio.playing() { "pause" } else { "play" }, true).on_hover_text(if self.audio.playing() { "Pause" } else { "Play" }).clicked() { self.toggle(ctx); }
                if transport_icon(ui, "next", false).on_hover_text("Next").clicked() { self.next(ctx, false); }
                let repeat_label = match self.settings.repeat { Repeat::Off => "Repeat off", Repeat::All => "Repeat all", Repeat::One => "Repeat one" };
                if transport_icon(ui, if self.settings.repeat == Repeat::One { "repeat1" } else { "repeat" }, self.settings.repeat != Repeat::Off).on_hover_text(repeat_label).clicked() { self.settings.repeat = match self.settings.repeat { Repeat::Off => Repeat::All, Repeat::All => Repeat::One, Repeat::One => Repeat::Off }; self.dirty = true; }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().slider_width = 82.0;
                    if ui.add(egui::Slider::new(&mut self.settings.volume, 0.0..=1.0).show_value(false)).on_hover_text("Volume").changed() { self.audio.volume(self.settings.volume); self.dirty = true; }
                    ui.label(RichText::new(format!("{}%", (self.settings.volume*100.0).round() as i32)).small().color(MUTED));
                });
            });
            if !self.status.is_empty() { ui.label(RichText::new(self.status.as_str()).small().color(MUTED)); }
        });
        egui::SidePanel::left("sidebar").frame(egui::Frame::new().fill(CONTAINER).inner_margin(12)).exact_width(190.0).resizable(false).show(ctx, |ui| {
            ui.add_space(14.0); ui.label(RichText::new("Pulse").size(26.0)); ui.add_space(24.0);
            ui.label(RichText::new("Library").small().color(MUTED));
            for (page, label) in [(Page::Songs,"All songs"), (Page::Artists,"Artists"), (Page::Albums,"Albums")] {
                if ui.add_sized([ui.available_width(), 44.0], egui::Button::new(RichText::new(label).color(if self.page == page { ON_SELECTED } else { MUTED })).fill(if self.page == page { SELECTED } else { Color32::TRANSPARENT }).frame(true)).clicked() { self.page = page; self.group = None; self.search.clear(); }
            }
            ui.add_space(16.0); ui.separator();
            if ui.add(egui::Button::new(RichText::new("+ Add folder").color(ON_PRIMARY)).fill(ACCENT)).clicked() { if let Some(path) = rfd::FileDialog::new().pick_folder() { self.enqueue(vec![path]); } }
            if ui.add(egui::Button::new(RichText::new("+ Add files").color(ACCENT)).fill(HIGH)).clicked() { if let Some(paths) = rfd::FileDialog::new().add_filter("Music", &["mp3","flac","wav","ogg","m4a","aac","mp4","aiff","aif"]).pick_files() { self.enqueue(paths); } }

            ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| { ui.label(RichText::new("v0.2.0").small().color(MUTED));
                ui.add_enabled_ui(self.scan.is_none(), |ui| { ui.menu_button("Library settings", |ui| { if ui.button("Clear library (keep files)").clicked() { self.clear(); ui.close_menu(); } }); });
            });
        });
        egui::SidePanel::right("now_playing").frame(egui::Frame::new().fill(CONTAINER).inner_margin(12)).exact_width(230.0).resizable(false).show(ctx, |ui| {
            ui.add_space(12.0); ui.label(RichText::new("Now playing").size(18.0)); ui.add_space(12.0);
            if let Some(cover) = &self.cover { let size = cover.size_vec2(); let factor = (198.0 / size.x).min(198.0 / size.y); ui.add(egui::Image::new((cover.id(), size)).fit_to_exact_size(size*factor)); }
            else { let (rect, _) = ui.allocate_exact_size(Vec2::splat(198.0), egui::Sense::hover()); ui.painter().rect_filled(rect, 16.0, HIGH); ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "♪", egui::FontId::proportional(54.0), MUTED); }
            if let Some(track) = self.current.and_then(|i| self.settings.tracks.get(i)) { ui.add_space(12.0); ui.label(RichText::new(track.title.as_str()).size(22.0)); ui.label(RichText::new(track.artist.as_str()).color(MUTED)); ui.label(&track.album); ui.separator(); ui.label(RichText::new(track.path.extension().unwrap_or_default().to_string_lossy().to_uppercase()).color(ACCENT)); }
            else { ui.heading("Nothing playing"); ui.label(RichText::new("Choose a song to begin.").color(MUTED)); }
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(10.0);
            let title = self.group.clone().unwrap_or_else(|| match self.page { Page::Songs => "All songs", Page::Artists => "Artists", Page::Albums => "Albums" }.into());
            ui.heading(RichText::new(title).size(32.0));
            ui.label(RichText::new(format!("{} tracks in your library", self.settings.tracks.len())).color(MUTED));
            ui.add_space(8.0);
            ui.add_sized([ui.available_width(), 42.0], egui::TextEdit::singleline(&mut self.search).hint_text("Search songs, artists or albums...").desired_width(f32::INFINITY));
            ui.add_space(8.0);
            if self.group.is_some() && ui.button("< Back").clicked() { self.group = None; self.search.clear(); }
            ui.separator();
            if self.settings.tracks.is_empty() { ui.add_space(40.0); ui.vertical_centered(|ui| { ui.heading("No music in your library"); ui.label("Import a music folder or drop some audio files."); }); return; }
            let q = self.search.to_lowercase();
            if self.page != Page::Songs && self.group.is_none() {
                let mut groups = std::collections::BTreeMap::<String, usize>::new();
                for t in &self.settings.tracks { let name = if self.page == Page::Artists { &t.artist } else { &t.album }; if name.to_lowercase().contains(&q) { *groups.entry(name.clone()).or_default() += 1; } }
                egui::ScrollArea::vertical().show(ui, |ui| { for (name, count) in groups { if ui.button(format!("{name}  ·  {count} tracks")).clicked() { self.group = Some(name); self.search.clear(); } } });
                return;
            }
            let mut indices: Vec<_> = self.settings.tracks.iter().enumerate().filter(|(_,t)| {
                let matches_group = self.group.as_ref().map_or(true, |g| if self.page == Page::Artists { &t.artist == g } else { &t.album == g });
                matches_group && (q.is_empty() || [&t.title, &t.artist, &t.album].iter().any(|s| s.to_lowercase().contains(&q)))
            }).map(|(i,_)| i).collect();
            indices.sort_by_cached_key(|&i| { let t = &self.settings.tracks[i]; (t.artist.to_lowercase(), t.album.to_lowercase(), t.title.to_lowercase()) });
            let mut play = None;
            let width = ui.available_width().max(180.0);
            let cols = [30.0, (width-96.0)*0.44, (width-96.0)*0.28, (width-96.0)*0.28, 48.0];
            let draw_columns = |ui: &mut egui::Ui, rect: egui::Rect, values: [&str; 5], color: Color32, header: bool| {
                let mut x = rect.left();
                for (j, value) in values.iter().enumerate() {
                    let cell = egui::Rect::from_min_size(egui::pos2(x+5.0, rect.top()), Vec2::new((cols[j]-10.0).max(1.0), rect.height()));
                    let painter = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
                    let font = egui::FontId::proportional(if header { 12.0 } else { 13.0 });
                    painter.text(cell.left_center(), egui::Align2::LEFT_CENTER, value, font, if header || j == 4 { MUTED } else { color });
                    x += cols[j];
                }
            };
            let (header, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), egui::Sense::hover());
            draw_columns(ui, header, ["#", "Title", "Artist", "Album", "Time"], MUTED, true);
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false,false]).show_rows(ui, 42.0, indices.len(), |ui, rows| {
                for row in rows {
                    let i = indices[row]; let t = &self.settings.tracks[i];
                    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 42.0), egui::Sense::click());
                    if self.selected == Some(i) || response.hovered() { ui.painter().rect_filled(rect, 12.0, if self.selected == Some(i) { SELECTED } else { HIGH }); }
                    let number = if self.current == Some(i) { if self.audio.playing() { "II".to_owned() } else { ">".to_owned() } } else { (row+1).to_string() };
                    let duration = stamp(t.seconds);
                    let color = if self.current == Some(i) { ACCENT } else { ui.visuals().text_color() };
                    draw_columns(ui, rect, [&number, &t.title, &t.artist, &t.album, &duration], color, false);
                    if response.clicked() { self.selected = Some(i); if response.interact_pointer_pos().map_or(false, |p| p.x < rect.left()+30.0) { play = Some(i); } }
                    if response.double_clicked() { play = Some(i); }
                }
            });
            if let Some(i) = play { if self.current == Some(i) && self.audio.playing() { self.audio.toggle(); } else { self.play(i, ctx, true); } }
        });
        if self.dirty && self.scan.is_none() && !ctx.input(|i| i.pointer.any_down()) { self.save(); }
        if self.scan.is_some() || self.audio.loaded() { ctx.request_repaint_after(Duration::from_millis(150)); }
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) { self.save(); }
}
fn transport_icon(ui: &mut egui::Ui, kind: &str, active: bool) -> egui::Response {
    let main = kind == "play" || kind == "pause";
    let (r, response) = ui.allocate_exact_size(Vec2::splat(if main { 48.0 } else { 36.0 }), egui::Sense::click());
    let p = ui.painter(); let c = r.center();
    if main { p.circle_filled(c, 23.0, if response.hovered() { ON_SELECTED } else { ACCENT }); }
    else if active || response.hovered() { p.rect_filled(r, 16.0, if active { SELECTED } else { CONTAINER }); }
    let color = if main { ON_PRIMARY } else if active { ACCENT } else { MUTED };
    let pt = |x: f32, y: f32| c + Vec2::new(x,y);
    let line = |a: (f32,f32), b: (f32,f32)| { p.line_segment([pt(a.0,a.1),pt(b.0,b.1)], egui::Stroke::new(1.8,color)); };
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
fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([1120.0, 720.0]).with_min_inner_size([850.0, 540.0]), ..Default::default() };
    eframe::run_native("Pulse Music", options, Box::new(|cc| Ok(Box::new(Pulse::new(cc)))))
}
