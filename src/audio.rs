use rodio::{Decoder, OutputStream, OutputStreamBuilder, Sink, Source};
use std::{fs::File, path::Path, time::Duration};

pub struct Audio {
    pub equalizer: crate::equalizer::Control,
    sink: Option<Sink>,
    outgoing: Option<(Sink, f32, f32)>,
    fade_attempted: bool,
    master_volume: f32,
    stream: Option<OutputStream>,
    pub duration: f32,
}
impl Audio {
    pub fn new() -> Self { Self { equalizer: crate::equalizer::Control::default(), sink: None, outgoing: None, fade_attempted: false, master_volume: 0.65, stream: None, duration: 0.0 } }
    pub fn load_transition(&mut self, path: &Path, volume: f32, fallback_duration: f32, fade: f32) -> Result<(), String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let decoder = Decoder::try_from(file).map_err(|e| e.to_string())?;
        let duration = decoder.total_duration().map(|d| d.as_secs_f32()).unwrap_or(fallback_duration);
        if self.stream.is_none() { self.stream = Some(OutputStreamBuilder::open_default_stream().map_err(|e| e.to_string())?); }
        self.outgoing.take();
        let old = self.sink.take();
        self.master_volume = volume;
        self.fade_attempted = false;
        let sink = Sink::connect_new(self.stream.as_ref().unwrap().mixer());
        if fade > 0.0 {
            if let Some(old) = old {
                let start = old.get_pos().as_secs_f32();
                self.outgoing = Some((old, start, fade));
            }
        }
        sink.set_volume(if self.outgoing.is_some() { 0.0 } else { volume });
        sink.append(crate::equalizer::Equalized::new(decoder, self.equalizer.clone()));
        self.sink = Some(sink);
        self.duration = duration;
        Ok(())
    }
    pub fn stop(&mut self) { self.outgoing.take(); self.fade_attempted = false; self.sink.take(); self.duration = 0.0; }
    pub fn toggle(&self) { if let Some(s) = &self.sink { if s.is_paused() { s.play(); if let Some((old, _, _)) = &self.outgoing { old.play(); } } else { self.pause(); } } }
    pub fn pause(&self) {
        if let Some(s) = &self.sink { s.pause(); }
        if let Some((old, _, _)) = &self.outgoing { old.pause(); }
    }
    pub fn loaded(&self) -> bool { self.sink.is_some() }
    pub fn playing(&self) -> bool { self.sink.as_ref().is_some_and(|s| !s.is_paused() && !s.empty()) }
    pub fn ended(&self) -> bool { self.sink.as_ref().is_some_and(|s| s.empty()) }
    pub fn position(&self) -> f32 { self.sink.as_ref().map_or(0.0, |s| s.get_pos().as_secs_f32()) }
    pub fn volume(&mut self, v: f32) { self.master_volume = v; self.tick_fade(); }
    pub fn tick_fade(&mut self) {
        if let Some((old, start, duration)) = &self.outgoing {
            let progress = if old.empty() { 1.0 } else { ((old.get_pos().as_secs_f32() - *start) / *duration).clamp(0.0, 1.0) };
            let angle = progress * std::f32::consts::FRAC_PI_2;
            old.set_volume(self.master_volume * angle.cos() * 0.70710677);
            if let Some(s) = &self.sink { s.set_volume(self.master_volume * angle.sin() * 0.70710677); }
            if progress >= 1.0 { self.cancel_fade(); }
        } else if let Some(s) = &self.sink { s.set_volume(self.master_volume); }
    }
    pub fn cancel_fade(&mut self) {
        self.outgoing.take();
        if let Some(s) = &self.sink { s.set_volume(self.master_volume); }
    }
    pub fn fade_due(&mut self, seconds: f32) -> Option<f32> {
        let remaining = self.duration - self.position();
        if !self.fade_attempted && self.outgoing.is_none() && self.playing() && self.duration > seconds * 2.0 && remaining > 0.15 && remaining <= seconds {
            self.fade_attempted = true;
            Some(remaining)
        } else { None }
    }
    pub fn seek(&mut self, position: f32) -> Result<(), String> {
        self.cancel_fade();
        self.fade_attempted = false;
        if let Some(s) = &self.sink { s.try_seek(Duration::from_secs_f32(position.max(0.0))).map_err(|e| e.to_string())?; }
        Ok(())
    }
}
