//! NIRUTUNER: a tuner for guitar and bass with a strobe and alternate
//! tunings. The audio passes through untouched (bit for bit) unless the
//! mute is on; the pitch is read from a copy on the audio thread with no
//! allocation and no latency.
pub mod detect;
pub mod display;
pub mod params;
pub mod tunings;

#[cfg(test)]
mod tests;

use detect::Detector;
use niruaudio::gui::EditorSpec;
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
pub use params::PARAMS;
use params::{MUTE, RESPONSE, TUNING};
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-guitar-standard.toml"),
    include_str!("../presets/03-drop-d.toml"),
    include_str!("../presets/09-c-sharp-standard.toml"),
    include_str!("../presets/04-drop-c.toml"),
    include_str!("../presets/05-b-standard.toml"),
    include_str!("../presets/06-baritone-b.toml"),
    include_str!("../presets/10-a-standard.toml"),
    include_str!("../presets/11-open-g.toml"),
    include_str!("../presets/07-bass-standard.toml"),
    include_str!("../presets/12-bass-b-standard.toml"),
    include_str!("../presets/08-bass-5-standard.toml"),
    include_str!("../presets/13-chromatic-432.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUTUNER",
    slug: "nirutuner",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Tuner for guitar and bass with a strobe and alternate tunings",
    clap_id: "io.github.nirucon.nirutuner",
    clap_features: &["audio-effect", "analyzer", "utility", "mono"],
    vst3_cid: [
        0x54, 0xbe, 0x83, 0xee, 0x91, 0x01, 0x47, 0x13, 0x9a, 0x9b, 0x97, 0x34, 0x5f, 0xd5, 0x93,
        0x25,
    ],
    vst3_category: "Fx|Analyzer",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirutuner",
    lv2_class: "lv2:AnalyserPlugin",
};

// Scope slots: what the audio thread shows the editor.
/// 0 no reading yet, 1 a live reading, 2 the last reading held.
pub const SC_STATE: usize = 0;
/// The smoothed frequency in Hz.
pub const SC_HZ: usize = 1;
/// The strobe phase, 0..1 turns of the slowest band.
pub const SC_PHASE: usize = 2;
/// The input peak in dBFS since the last update.
pub const SC_LEVEL: usize = 3;
pub const SCOPE_LEN: usize = 4;

pub const STATE_NONE: f32 = 0.0;
pub const STATE_LIVE: f32 = 1.0;
pub const STATE_HOLD: f32 = 2.0;

/// Strobe speed: turns a second of the slowest band per cent off.
pub const STROBE_RATE: f32 = 0.12;
/// Display updates a second.
const PUBLISH_HZ: f32 = 30.0;

/// The reading after smoothing and hold, fed by the detector.
pub struct Reader {
    /// The smoothed pitch as a fractional MIDI note at A4 = 440 (the
    /// reference only moves the target, not the measurement).
    pub pitch: f64,
    pub live: bool,
    pub has: bool,
    cand: f64,
    cand_n: u32,
    unvoiced: u32,
}

impl Default for Reader {
    fn default() -> Self {
        Self::new()
    }
}

impl Reader {
    pub fn new() -> Self {
        Reader {
            pitch: 0.0,
            live: false,
            has: false,
            cand: 0.0,
            cand_n: 0,
            unvoiced: 0,
        }
    }

    /// One detector reading. `response` is the parameter's index.
    pub fn feed(&mut self, r: &detect::Reading, response: usize) {
        let (alpha, confirm) = match response {
            params::FAST => (0.55, 1),
            params::MEDIUM => (0.25, 2),
            _ => (0.1, 3),
        };
        if !r.voiced || r.hz <= 0.0 {
            self.unvoiced += 1;
            self.cand_n = 0;
            if self.unvoiced >= 3 {
                self.live = false;
            }
            return;
        }
        self.unvoiced = 0;
        let m = 69.0 + 12.0 * (r.hz / 440.0).log2();
        if self.live && (m - self.pitch).abs() < 0.4 {
            self.pitch += alpha * (m - self.pitch);
            self.cand_n = 0;
            return;
        }
        // A new note (or the first): believe it once it repeats.
        if self.cand_n > 0 && (m - self.cand).abs() < 0.3 {
            self.cand_n += 1;
            self.cand += 0.5 * (m - self.cand);
        } else {
            self.cand = m;
            self.cand_n = 1;
        }
        if self.cand_n >= confirm {
            self.pitch = m;
            self.live = true;
            self.has = true;
            self.cand_n = 0;
        }
    }

    pub fn hz(&self) -> f64 {
        440.0 * ((self.pitch - 69.0) / 12.0).exp2()
    }

    pub fn reset(&mut self) {
        *self = Reader::new();
    }
}

pub struct NiruTuner {
    sr: f32,
    shared: Arc<Shared>,
    pub detector: Detector,
    pub reader: Reader,
    /// Output gain for the mute (1 is untouched).
    gain: f32,
    gain_step: f32,
    publish_every: usize,
    publish_left: usize,
    since_publish: usize,
    phase: f32,
    peak: f32,
}

impl NiruTuner {
    /// Put the analysis into the display's slots.
    fn publish(&mut self, values: &[f32]) {
        let dt = self.since_publish as f32 / self.sr;
        self.since_publish = 0;
        let state = if self.reader.live {
            STATE_LIVE
        } else if self.reader.has {
            STATE_HOLD
        } else {
            STATE_NONE
        };
        let hz = self.reader.hz() as f32;
        if self.reader.live {
            let a4 = params::reference(values[params::REFERENCE]);
            let t = tunings::target(hz, a4, values[TUNING] as usize);
            let cents = t.cents.clamp(-600.0, 600.0);
            self.phase = (self.phase + cents * STROBE_RATE * dt).rem_euclid(1.0);
        }
        let sc = &self.shared.scope;
        sc[SC_STATE].set(state);
        sc[SC_HZ].set(if self.reader.has { hz } else { 0.0 });
        sc[SC_PHASE].set(self.phase);
        let level = 20.0 * self.peak.max(1e-6).log10();
        sc[SC_LEVEL].set(level);
        self.peak = 0.0;
    }
}

impl Plugin for NiruTuner {
    fn info() -> &'static PluginInfo {
        static I: PluginInfo = INFO;
        &I
    }
    fn params() -> &'static [ParamInfo] {
        &PARAMS
    }
    fn factory_presets() -> &'static [&'static str] {
        FACTORY
    }
    fn editor() -> EditorSpec {
        display::editor_spec()
    }
    fn scope_len() -> usize {
        SCOPE_LEN
    }
    fn draw_display(
        id: u32,
        c: &mut niruaudio::gui::canvas::Canvas,
        rect: niruaudio::gui::canvas::R,
        shared: &Shared,
        pal: &niruaudio::gui::theme::Palette,
    ) {
        display::draw(id, c, rect, shared, pal);
    }
    fn draw_display_background(
        id: u32,
        c: &mut niruaudio::gui::canvas::Canvas,
        rect: niruaudio::gui::canvas::R,
        pal: &niruaudio::gui::theme::Palette,
    ) {
        display::background(id, c, rect, pal);
    }
    fn display_look(id: u32, shared: &Shared) -> u64 {
        display::look(id, shared)
    }
    fn display_mouse(
        id: u32,
        ev: niruaudio::gui::editor::MouseEvent,
        x: f32,
        y: f32,
        rect: niruaudio::gui::canvas::R,
        shared: &Shared,
    ) -> bool {
        display::mouse(id, ev, x, y, rect, shared)
    }
    fn new(sr: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let sr = sr.max(8000.0);
        let publish_every = (sr / PUBLISH_HZ).round() as usize;
        NiruTuner {
            sr,
            shared,
            detector: Detector::new(sr),
            reader: Reader::new(),
            gain: 1.0,
            gain_step: 1.0 / (0.005 * sr),
            publish_every,
            publish_left: publish_every,
            since_publish: 0,
            phase: 0.0,
            peak: 0.0,
        }
    }
    fn reset(&mut self) {
        self.detector.reset();
        self.reader.reset();
        self.publish_left = self.publish_every;
        self.since_publish = 0;
    }
    fn process(&mut self, values: &[f32], _ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        let response = values[RESPONSE] as usize;
        // Analyse a mono copy, read in place.
        let mut peak = self.peak;
        let mut k = 0;
        while k < n {
            let chunk = (n - k).min(self.publish_left);
            for i in k..k + chunk {
                let x = 0.5 * (l[i] + r[i]);
                // Garbage in (NaN, infinities, absurd levels) must not
                // poison the analysis; the output is left alone.
                let x = if x.is_finite() {
                    x.clamp(-8.0, 8.0)
                } else {
                    0.0
                };
                peak = peak.max(x.abs());
                if self.detector.push(x) {
                    let reading = self.detector.out;
                    self.reader.feed(&reading, response);
                }
            }
            k += chunk;
            self.since_publish += chunk;
            self.publish_left -= chunk;
            if self.publish_left == 0 {
                self.publish_left = self.publish_every;
                self.peak = peak;
                self.publish(values);
                peak = 0.0;
            }
        }
        self.peak = peak;
        // The mute: a 5 ms ramp, and nothing at all touched while open.
        let target = if values[MUTE] >= 0.5 { 0.0 } else { 1.0 };
        if self.gain == target {
            if target == 0.0 {
                l[..n].fill(0.0);
                r[..n].fill(0.0);
            }
            return;
        }
        for i in 0..n {
            if self.gain < target {
                self.gain = (self.gain + self.gain_step).min(1.0);
            } else if self.gain > target {
                self.gain = (self.gain - self.gain_step).max(0.0);
            }
            l[i] *= self.gain;
            r[i] *= self.gain;
        }
    }
}

niruaudio::export_plugin!(NiruTuner);
