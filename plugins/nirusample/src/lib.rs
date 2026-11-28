//! NIRUSAMPLE: a sampler and granular instrument for field recordings,
//! ritual objects, scrap metal, voices and drones.
//!
//! One sample (WAV, any rate, resampled on load) played three ways:
//! Classic (pitched across the keyboard, one-shot or looped with a
//! crossfade, reverse), Granular (position, spray, grain size, density,
//! pitch scatter, freeze and time stretch) and Slice (equal parts or cut at
//! transients, from C1 up). Up to 16 voices with mono and legato glide, an
//! ADSR, a ladder or state-variable filter with its own envelope, an LFO,
//! then drive, tape age, width and a dark reverb send. CLAP and VST3.
pub mod display;
pub mod dsp;
pub mod engine;
pub mod fx;
pub mod params;
pub mod resample;
pub mod sample;
#[cfg(test)]
mod tests;
pub mod wav;

use engine::Engine;
use fx::{Effects, FxParams};
use niruaudio::dsp::db_to_gain;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo, PluginKind};
use niruaudio::shared::Shared;
use params::*;
use sample::{Loader, Mailbox, Sample, HEADS, S_HEADS, S_NSLICES, S_SLICES, S_SLICE_GEN};
use std::sync::Arc;

pub use params::PARAMS;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-field-drone.toml"),
    include_str!("../presets/03-glacier-grains.toml"),
    include_str!("../presets/04-bowed-metal.toml"),
    include_str!("../presets/15-sub-rumble.toml"),
    include_str!("../presets/17-frozen-breath.toml"),
    include_str!("../presets/05-chant-pad.toml"),
    include_str!("../presets/06-infinite-bell.toml"),
    include_str!("../presets/20-noir-keys.toml"),
    include_str!("../presets/21-haunted-music-box.toml"),
    include_str!("../presets/07-stretched-voice.toml"),
    include_str!("../presets/08-distant-choir.toml"),
    include_str!("../presets/16-throat-of-the-earth.toml"),
    include_str!("../presets/22-litany-loop.toml"),
    include_str!("../presets/09-reverse-ghost.toml"),
    include_str!("../presets/10-tape-loop.toml"),
    include_str!("../presets/11-granular-storm.toml"),
    include_str!("../presets/18-cavern-drip.toml"),
    include_str!("../presets/12-scrap-metal-keys.toml"),
    include_str!("../presets/13-ritual-objects.toml"),
    include_str!("../presets/14-rust-rhythm.toml"),
    include_str!("../presets/19-furnace-hits.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUSAMPLE",
    slug: "nirusample",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description:
        "Sampler and granular instrument for field recordings, ritual objects, metal and voices",
    clap_id: "io.github.nirucon.nirusample",
    clap_features: &["instrument", "sampler", "granular", "stereo"],
    vst3_cid: [
        0x86, 0x59, 0xaf, 0x57, 0xef, 0xe3, 0x4c, 0x6a, 0x80, 0x72, 0xb8, 0x3c, 0xe6, 0xcc, 0x1a,
        0xfd,
    ],
    vst3_category: "Instrument|Sampler",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirusample",
    lv2_class: "lv2:InstrumentPlugin",
};

/// Text slots saved with the project: the sample file.
pub const STRINGS: &[&str] = &["sample"];

pub const WIDTH_PX: f32 = 980.0;
pub const HEIGHT_PX: f32 = 560.0;
/// The waveform display.
pub const WAVE_RECT: R = R::new(16.0, 112.0, 832.0, 122.0);

type Row = &'static [(&'static str, &'static [(usize, &'static str)])];

const ROW1: Row = &[
    (
        "Sample",
        &[
            (ROOT, "Root"),
            (TRANSPOSE, "Transpose"),
            (FINE, "Fine"),
            (START, "Start"),
            (END, "End"),
            (LOOP_START, "Loop In"),
            (LOOP_END, "Loop Out"),
            (XFADE, "X-Fade"),
        ],
    ),
    (
        "Granular",
        &[
            (POSITION, "Position"),
            (SPRAY, "Spray"),
            (SIZE, "Size"),
            (DENSITY, "Density"),
            (SCATTER, "Scatter"),
            (STRETCH, "Stretch"),
        ],
    ),
];

const ROW2: Row = &[
    (
        "Voice",
        &[
            (VOICES, "Voices"),
            (VOICE_MODE, "Mode"),
            (GLIDE, "Glide"),
            (BEND, "Bend"),
            (VELOCITY, "Velocity"),
        ],
    ),
    (
        "Amp",
        &[
            (ATTACK, "Attack"),
            (DECAY, "Decay"),
            (SUSTAIN, "Sustain"),
            (RELEASE, "Release"),
        ],
    ),
    (
        "Filter",
        &[
            (FILTER, "Type"),
            (CUTOFF, "Cutoff"),
            (RESO, "Reso"),
            (FENV, "Env"),
            (FATTACK, "F Attack"),
            (FDECAY, "F Decay"),
            (KEYTRACK, "Key"),
        ],
    ),
];

const ROW3: Row = &[
    ("Slice", &[(SLICES, "Slices"), (SENS, "Sense")]),
    (
        "LFO",
        &[
            (LFO_SHAPE, "Shape"),
            (LFO_RATE, "Rate"),
            (LFO_PITCH, "Pitch"),
            (LFO_FILTER, "Cutoff"),
            (LFO_POS, "Position"),
        ],
    ),
    (
        "Character",
        &[
            (DRIVE, "Drive"),
            (AGE, "Age"),
            (REVERB, "Reverb"),
            (RV_SIZE, "Size"),
            (RV_DECAY, "Decay"),
            (WIDTH, "Width"),
            (OUTPUT, "Output"),
        ],
    ),
];

/// Groups side by side across the editor, knobs spread evenly.
fn row(out: &mut Vec<Widget>, y: f32, groups: Row) {
    const PAD: f32 = 6.0;
    const GAP: f32 = 8.0;
    const H: f32 = 94.0;
    let knobs: usize = groups.iter().map(|g| g.1.len()).sum();
    let g = groups.len() as f32;
    let slot = (WIDTH_PX - 32.0 - g * 2.0 * PAD - (g - 1.0) * GAP) / knobs as f32;
    let mut x = 16.0;
    for (label, ks) in groups {
        let w = ks.len() as f32 * slot + 2.0 * PAD;
        out.push(Widget::Group {
            rect: R::new(x, y, w, H),
            label,
        });
        for (k, (param, name)) in ks.iter().enumerate() {
            out.push(Widget::Knob {
                param: *param,
                x: x + PAD + (k as f32 + 0.5) * slot,
                y: y + 56.0,
                size: 36.0,
                label: name,
            });
        }
        x += w + GAP;
    }
}

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let mut w = vec![
        Widget::File {
            slot: 0,
            rect: R::new(16.0, 76.0, 300.0, 28.0),
            label: "Sample",
            exts: &["wav"],
            library: "samples",
            link: None,
        },
        Widget::Switch {
            param: MODE,
            rect: R::new(332.0, 78.0, 258.0, 24.0),
            label: "Play mode",
        },
        Widget::Switch {
            param: SLICE_MODE,
            rect: R::new(606.0, 78.0, 208.0, 24.0),
            label: "Slice by",
        },
        Widget::Display {
            rect: WAVE_RECT,
            id: 0,
        },
    ];
    let tx = WAVE_RECT.right() + 10.0;
    let tw = WIDTH_PX - 16.0 - tx;
    for (k, (param, label)) in [
        (LOOP, "Loop"),
        (REVERSE, "Reverse"),
        (FREEZE, "Freeze"),
        (NORMALIZE, "Normalize"),
    ]
    .into_iter()
    .enumerate()
    {
        w.push(Widget::Toggle {
            param,
            rect: R::new(tx, WAVE_RECT.y + 2.0 + k as f32 * 31.0, tw, 24.0),
            label,
        });
    }
    row(&mut w, 242.0, ROW1);
    row(&mut w, 342.0, ROW2);
    row(&mut w, 442.0, ROW3);
    EditorSpec {
        width: WIDTH_PX,
        height: HEIGHT_PX,
        tagline: "SAMPLER",
        widgets: w,
        ..Default::default()
    }
}

/// The effect settings from the parameter values.
pub fn fx_params(v: &[f32]) -> FxParams {
    let age = v[AGE] * 0.01;
    FxParams {
        tape_drive: v[DRIVE] * 0.01,
        tape_mix: 1.0,
        tape_age: age,
        tape_wow: age * 0.8,
        rv_size: v[RV_SIZE] * 0.01,
        rv_decay_s: v[RV_DECAY] * 0.001,
        rv_tone: 0.25,
        rv_mix: v[REVERB] * 0.01,
    }
}

pub struct NiruSample {
    shared: Arc<Shared>,
    sr: f32,
    pub engine: Engine,
    fx: Effects,
    mail: Arc<Mailbox<Sample>>,
    _loader: Loader,
    /// Fading out before a new sample comes in.
    fade: f32,
    fade_step: f32,
    tail: u32,
    heads: [f32; HEADS],
}

impl NiruSample {
    /// Whether a sample is in place (tests and the snap tool).
    pub fn has_sample(&self) -> bool {
        self.engine.sample.is_some()
    }

    fn take_sample(&mut self) {
        if !self.mail.pending() {
            self.fade = 1.0;
            return;
        }
        if (self.engine.busy_voices() == 0 || self.fade <= 0.0)
            && self.mail.take(&mut self.engine.sample)
        {
            // The old sample now waits in the mailbox for the loader.
            self.engine.sample_changed();
            self.fade = 1.0;
        }
    }

    fn write_scope(&mut self, values: &[f32]) {
        let sc = &self.shared.scope;
        let n = self.engine.heads(values, &mut self.heads);
        for k in 0..HEADS {
            sc[S_HEADS + k].set(if k < n { self.heads[k] } else { -1.0 });
        }
        if self.engine.slices_changed {
            self.engine.slices_changed = false;
            let len = self
                .engine
                .sample
                .as_ref()
                .map(|s| s.len.max(1) as f64)
                .unwrap_or(1.0);
            let ns = self.engine.nslices;
            sc[S_NSLICES].set(ns as f32);
            for k in 0..=ns.min(sample::MAX_SLICES) {
                sc[S_SLICES + k].set((self.engine.bounds[k] / len) as f32);
            }
            let g = &sc[S_SLICE_GEN];
            g.set((g.get() + 1.0) % 1.0e6);
        }
    }
}

impl Plugin for NiruSample {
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
        editor_spec()
    }
    fn kind() -> PluginKind {
        PluginKind::Instrument
    }
    fn strings() -> &'static [&'static str] {
        STRINGS
    }
    fn scope_len() -> usize {
        sample::SCOPE_LEN
    }
    fn lv2() -> bool {
        false
    }

    fn new(sample_rate: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let sr = sample_rate.max(8000.0);
        let mail = Arc::new(Mailbox::default());
        let loader = sample::spawn(shared.clone(), sr, mail.clone());
        let mut engine = Engine::new(sr);
        // No sample chosen yet: start with the built-in sound at once, so a
        // new instance plays from its first block (the loader then posts
        // the same, or the project's sample, when it has read it).
        if !cfg!(test) && shared.string(0).is_empty() {
            engine.sample = Some(Box::new(sample::builtin_demo(sr)));
            engine.sample_changed();
        }
        NiruSample {
            shared,
            sr,
            engine,
            fx: Effects::new(sr),
            mail,
            _loader: loader,
            fade: 1.0,
            fade_step: 1.0 / (0.01 * sr),
            tail: 0,
            heads: [-1.0; HEADS],
        }
    }

    fn reset(&mut self) {
        self.engine.reset();
        self.fx.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.take_sample();
        self.engine.process(values, ctx.notes, l, r);
        if self.mail.pending() {
            // A new sample is waiting: fade the voices out, then swap.
            for i in 0..l.len() {
                self.fade = (self.fade - self.fade_step).max(0.0);
                l[i] *= self.fade;
                r[i] *= self.fade;
            }
        }
        let p = fx_params(values);
        self.fx
            .process(&p, values[WIDTH] * 0.01, db_to_gain(values[OUTPUT]), l, r);
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            *a = dsp::ceiling(if a.is_finite() { *a } else { 0.0 }, 0.98, 0.85);
            *b = dsp::ceiling(if b.is_finite() { *b } else { 0.0 }, 0.98, 0.85);
        }
        self.write_scope(values);
        self.tail = ((values[RELEASE] * 0.001 + Effects::tail_s(&p)) * self.sr) as u32;
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        display::draw(id, c, rect, shared, pal);
    }
    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        display::background(id, c, rect, pal);
    }
    fn display_look(id: u32, shared: &Shared) -> u64 {
        display::look(id, shared)
    }
    fn display_mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
        display::mouse(id, ev, x, y, rect, shared)
    }
    fn tail_samples(&self) -> u32 {
        self.tail
    }
}

niruaudio::export_plugin!(NiruSample);
