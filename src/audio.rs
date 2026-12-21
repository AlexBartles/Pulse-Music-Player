use rodio::{Decoder, OutputStream, OutputStreamBuilder, Sink, Source};
use std::{fs::File, path::Path, time::Duration};

pub struct Audio {
    pub equalizer: crate::equalizer::Control,
    sink: Option<Sink>,
    stream: Option<OutputStream>,
    pub duration: f32,
}
impl Audio {
    pub fn new() -> Self { Self { equalizer: crate::equalizer::Control::default(), sink: None, stream: None, duration: 0.0 } }
    pub fn load(&mut self, path: &Path, volume: f32, fallback_duration: f32) -> Result<(), String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let decoder = Decoder::try_from(file).map_err(|e| e.to_string())?;
        let duration = decoder.total_duration().map(|d| d.as_secs_f32()).unwrap_or(fallback_duration);
        if self.stream.is_none() { self.stream = Some(OutputStreamBuilder::open_default_stream().map_err(|e| e.to_string())?); }
        self.sink.take();
        let sink = Sink::connect_new(self.stream.as_ref().unwrap().mixer());
        sink.set_volume(volume);
        sink.append(crate::equalizer::Equalized::new(decoder, self.equalizer.clone()));
        self.sink = Some(sink);
        self.duration = duration;
        Ok(())
    }
    pub fn stop(&mut self) { self.sink.take(); self.duration = 0.0; }
    pub fn toggle(&self) { if let Some(s) = &self.sink { if s.is_paused() { s.play(); } else { s.pause(); } } }
    pub fn pause(&self) { if let Some(s) = &self.sink { s.pause(); } }
    pub fn loaded(&self) -> bool { self.sink.is_some() }
    pub fn playing(&self) -> bool { self.sink.as_ref().is_some_and(|s| !s.is_paused() && !s.empty()) }
    pub fn ended(&self) -> bool { self.sink.as_ref().is_some_and(|s| s.empty()) }
    pub fn position(&self) -> f32 { self.sink.as_ref().map_or(0.0, |s| s.get_pos().as_secs_f32()) }
    pub fn volume(&self, v: f32) { if let Some(s) = &self.sink { s.set_volume(v); } }
    pub fn seek(&self, position: f32) -> Result<(), String> {
        if let Some(s) = &self.sink { s.try_seek(Duration::from_secs_f32(position.max(0.0))).map_err(|e| e.to_string())?; }
        Ok(())
    }
}
