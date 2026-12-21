use rodio::Source;
use serde::{Deserialize, Serialize};
use std::{sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}}, time::Duration};

pub const FREQUENCIES: [f32; 10] = [31.25, 62.5, 125., 250., 500., 1000., 2000., 4000., 8000., 16000.];
pub const LABELS: [&str; 10] = ["31 Hz", "62 Hz", "125 Hz", "250 Hz", "500 Hz", "1 kHz", "2 kHz", "4 kHz", "8 kHz", "16 kHz"];
pub const PRESETS: [(&str, [f32; 10]); 5] = [
    ("Flat", [0.; 10]), ("Bass boost", [6.,5.,4.,2.,0.,0.,0.,0.,0.,0.]),
    ("Rock", [5.,3.,-2.,-3.,0.,2.,4.,5.,4.,3.]),
    ("Pop", [-1.,2.,4.,5.,3.,0.,-1.,-1.,1.,2.]),
    ("Classical", [4.,3.,2.,0.,-2.,-2.,0.,2.,3.,4.]),
];
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config { pub enabled: bool, pub bands: [f32; 10] }
impl Config {
    pub fn sanitize(&mut self) { for g in &mut self.bands { *g = if g.is_finite() { g.clamp(-12.,12.) } else { 0. }; } }
}
#[derive(Clone, Default)]
pub struct Control(Arc<Shared>);
#[derive(Default)]
struct Shared { config: Mutex<Config>, revision: AtomicU64 }
impl Control {
    pub fn set(&self, mut config: Config) {
        config.sanitize();
        let mut current = self.0.config.lock().unwrap_or_else(|e| e.into_inner());
        if *current != config { *current = config; self.0.revision.fetch_add(1, Ordering::Release); }
    }
}
#[derive(Clone, Copy)]
struct Coeff { b0: f32, b1: f32, b2: f32, a1: f32, a2: f32 }
impl Coeff {
    fn peak(freq: f32, gain: f32, rate: u32) -> Self {
        if gain == 0. || freq >= rate as f32 * 0.48 { return Self { b0:1., b1:0., b2:0., a1:0., a2:0. }; }
        let a = 10_f64.powf(gain as f64 / 40.);
        let w = 2. * std::f64::consts::PI * freq as f64 / rate as f64;
        let alpha = w.sin() / (2. * 1.4);
        let a0 = 1. + alpha / a;
        Self { b0: ((1.+alpha*a)/a0) as f32, b1: (-2.*w.cos()/a0) as f32,
            b2: ((1.-alpha*a)/a0) as f32, a1: (-2.*w.cos()/a0) as f32, a2: ((1.-alpha/a)/a0) as f32 }
    }
}
#[derive(Clone, Copy, Default)]
struct State { z1: f32, z2: f32 }
impl State {
    fn process(&mut self, x: f32, c: Coeff) -> f32 {
        let y = c.b0*x + self.z1;
        self.z1 = c.b1*x - c.a1*y + self.z2;
        self.z2 = c.b2*x - c.a2*y;
        y
    }
}
pub struct Equalized<S> {
    inner: S, control: Control, revision: u64, rate: u32, channels: u16,
    channel: usize, config: Config, coeff: [Coeff;10], states: Vec<[State;10]>, headroom: f32,
}
impl<S: Source> Equalized<S> {
    pub fn new(inner: S, control: Control) -> Self {
        let mut result = Self { inner, control, revision: u64::MAX, rate:0, channels:0, channel:0,
            config:Config::default(), coeff: [Coeff::peak(0.,0.,1);10], states:Vec::new(), headroom:1. };
        result.refresh(); result
    }
    fn refresh(&mut self) {
        let revision = self.control.0.revision.load(Ordering::Acquire);
        let rate = self.inner.sample_rate(); let channels = self.inner.channels();
        if revision == self.revision && rate == self.rate && channels == self.channels { return; }
        self.config = *self.control.0.config.lock().unwrap_or_else(|e| e.into_inner());
        self.revision = revision; self.rate = rate; self.channels = channels;
        self.coeff = std::array::from_fn(|i| Coeff::peak(FREQUENCIES[i], self.config.bands[i], rate));
        self.states = vec![[State::default();10]; channels.max(1) as usize]; self.channel = 0;
        let boost: f32 = self.config.bands.iter().zip(FREQUENCIES).filter(|(_, f)| *f < rate as f32 * 0.48).map(|(g,_)| g.max(0.)).sum();
        self.headroom = 10_f32.powf(-boost/20.);
    }
}
impl<S: Source> Iterator for Equalized<S> {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.channel == 0 { self.refresh(); }
        let mut x = self.inner.next()?;
        if self.config.enabled && self.config.bands.iter().any(|g| *g != 0.) {
            x *= self.headroom;
            for (state, coeff) in self.states[self.channel].iter_mut().zip(self.coeff) { x = state.process(x, coeff); }
            x = x.clamp(-1.,1.);
        }
        self.channel = (self.channel + 1) % self.channels.max(1) as usize;
        Some(x)
    }
    fn size_hint(&self) -> (usize, Option<usize>) { self.inner.size_hint() }
}
impl<S: Source> Source for Equalized<S> {
    fn current_span_len(&self) -> Option<usize> { self.inner.current_span_len() }
    fn channels(&self) -> u16 { self.inner.channels() }
    fn sample_rate(&self) -> u32 { self.inner.sample_rate() }
    fn total_duration(&self) -> Option<Duration> { self.inner.total_duration() }
    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        self.inner.try_seek(pos)?;
        self.revision = u64::MAX; self.refresh(); Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn bypass_is_exact() {
        let input = vec![0.1, -0.2, 0.3, -0.4];
        let source = rodio::buffer::SamplesBuffer::new(2, 48000, input.clone());
        assert_eq!(Equalized::new(source, Control::default()).collect::<Vec<_>>(), input);
    }
    #[test] fn channels_are_independent() {
        let control = Control::default(); control.set(Config { enabled:true, bands:[6.;10] });
        let input: Vec<f32> = (0..1000).flat_map(|i| [if i == 0 { 1. } else { 0. }, 0.]).collect();
        let output: Vec<_> = Equalized::new(rodio::buffer::SamplesBuffer::new(2,48000,input),control).collect();
        assert!(output.iter().all(|v| v.is_finite())); assert!(output.iter().skip(1).step_by(2).all(|v| *v == 0.));
    }
}
