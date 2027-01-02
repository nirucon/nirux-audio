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
//!
//! 0.9: a studio around the sampler, on pages: EDIT (zoom, select, cut,
//! clean up, pitch and loop tools, repair), EFFECTS (printed into the
//! sample), RECORD (the track input, the desktop or one application
//! through PipeWire) and LIBRARY (the shared sample folder).
pub mod analyze;
pub mod audio;
pub mod capture;
pub mod decode;
pub mod display;
pub mod dsp;
pub mod edit;
pub mod engine;
pub mod fx;
pub mod json;
pub mod library;
pub mod meta;
pub mod multi;
pub mod ownsample;
pub mod params;
pub mod peaks;
pub mod player;
pub mod print;
pub mod repair;
pub mod resample;
pub mod sample;
pub mod studio;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_drumpack11;
#[cfg(test)]
mod tests_drums;
#[cfg(test)]
mod tests_multi;
#[cfg(test)]
mod tests_studio;
pub mod ui;
pub mod wav;

use engine::Engine;
use fx::{Effects, FxParams};
use niruaudio::dsp::db_to_gain;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::editor::ALL_PAGES;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo, PluginKind};
use niruaudio::shared::Shared;
use params::*;
use sample::{Loader, Mailbox, Sample, HEADS, S_HEADS, S_NSLICES, S_PAGE, S_SLICES, S_SLICE_GEN};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use studio::{Studio, Worker, REC_IDLE};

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

/// Text slots saved with the project: the sample file, the original of
/// an edited sample, and what was typed on the LIBRARY page (append only).
pub const STRINGS: &[&str] = &[
    "sample",
    "original",
    "save_name",
    "save_tags",
    "search",
    "rename",
    "entry_tags",
    // 1.7.0 timing: "1" once the trigger was chosen by hand.
    "trigger_set",
    // MULTI: the instrument pack (relative to the instrument home when it
    // is inside it), its absolute path, and the loops set by hand.
    "pack",
    "pack_abs",
    "loops",
    // Drum pieces: the piece of a layered drum pack (`KICK_BlackEarth`,
    // `HAT`, or `sfz:FROST.sfz:42,44`), and the keys its articulations
    // play (`Closed=42,Open=46`; empty: the pack's own).
    "piece",
    "piece_map",
    // 1.19 own instrument: SAMPLE MY INSTRUMENT's name and zones.
    "own_name",
    "own_zones",
];

pub const WIDTH_PX: f32 = 980.0;
pub const HEIGHT_PX: f32 = 594.0;
/// The PLAY page sits this much lower than before 0.9 (the tabs above).
pub const TOP: f32 = 34.0;
/// The waveform display.
pub const WAVE_RECT: R = R::new(16.0, 112.0 + TOP, 832.0, 122.0);
/// The page tabs.
pub const TABS: R = R::new(16.0, 60.0, 640.0, 24.0);
/// Where the other pages draw.
pub const PAGE_RECT: R = R::new(16.0, 96.0, 948.0, 486.0);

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
            rect: R::new(16.0, 76.0 + TOP, 300.0, 28.0),
            label: "Sample",
            exts: decode::EXTS,
            library: "samples",
            link: None,
        },
        Widget::Switch {
            param: MODE,
            rect: R::new(332.0, 78.0 + TOP, 258.0, 24.0),
            label: "Play mode",
        },
        Widget::Switch {
            param: SLICE_MODE,
            rect: R::new(606.0, 78.0 + TOP, 208.0, 24.0),
            label: "Slice by",
        },
        Widget::Switch {
            param: TRIGGER,
            rect: R::new(828.0, 78.0 + TOP, 136.0, 24.0),
            label: "Trigger",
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
    row(&mut w, 242.0 + TOP, ROW1);
    row(&mut w, 342.0 + TOP, ROW2);
    row(&mut w, 442.0 + TOP, ROW3);
    let mut pages = vec![studio::PAGE_PLAY as u8; w.len()];
    for (page, id) in [
        (studio::PAGE_EDIT, ui::ID_EDIT),
        (studio::PAGE_FX, ui::ID_FX),
        (studio::PAGE_RECORD, ui::ID_RECORD),
        (studio::PAGE_LIBRARY, ui::ID_LIBRARY),
        (studio::PAGE_PACKS, ui::ID_PACKS),
        (studio::PAGE_OWN, ui::ID_OWN),
    ] {
        w.push(Widget::Display {
            rect: PAGE_RECT,
            id,
        });
        pages.push(page as u8);
    }
    // PLAY/STOP and LOOP on every page.
    w.push(Widget::Display {
        rect: ui::TRANSPORT_R,
        id: ui::ID_TRANSPORT,
    });
    pages.push(ALL_PAGES);
    EditorSpec {
        width: WIDTH_PX,
        height: HEIGHT_PX,
        tagline: "SAMPLER",
        widgets: w,
        pages: studio::PAGES,
        page_tabs: TABS,
        page_slot: S_PAGE,
        widget_page: pages,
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
    pub studio: Arc<Studio>,
    _worker: Worker,
    player: player::Player,
    /// The track input, interleaved for the recorder (max block x 2).
    rec_buf: Vec<f32>,
    /// The track input kept for monitoring.
    mon: [Vec<f32>; 2],
    /// Fading out before a new sample comes in.
    fade: f32,
    fade_step: f32,
    tail: u32,
    heads: [f32; HEADS],
    /// MULTI: the instrument the loader posts, its streamer and loader,
    /// and what the editor shows of it.
    multi_mail: Arc<Mailbox<multi::Loaded>>,
    pub streamer: Arc<multi::Streamer>,
    multi_loader: multi::Loader,
    pub multi_status: Arc<multi::Status>,
}

impl Drop for NiruSample {
    fn drop(&mut self) {
        self.streamer.quit.store(true, Ordering::Release);
    }
}

impl NiruSample {
    /// Whether an instrument pack is in place (tests).
    pub fn has_pack(&self) -> bool {
        self.engine.multi.is_some()
    }

    /// Wait until the pack loader has finished with the current text slots
    /// (tests; at most `secs`).
    pub fn wait_pack(&self, secs: f32) -> bool {
        let t = std::time::Instant::now();
        while t.elapsed().as_secs_f32() < secs {
            if self.multi_loader.done.load(Ordering::Acquire)
                == self.shared.strings_gen.load(Ordering::Acquire)
            {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        false
    }

    /// Whether a sample is in place (tests and the snap tool).
    pub fn has_sample(&self) -> bool {
        self.engine.sample.is_some()
    }

    /// Rendering faster than real time: wait (at most 30 s) until the
    /// loader has read the sample the project names, so a bounce right
    /// after opening a project does not start with the built-in sound.
    fn wait_offline(&self) {
        use std::sync::atomic::Ordering;
        use std::time::{Duration, Instant};
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(30)
            && !self._loader.quit.load(Ordering::Acquire)
            && self._loader.done.load(Ordering::Acquire)
                != self.shared.strings_gen.load(Ordering::Acquire)
        {
            std::thread::sleep(Duration::from_millis(2));
        }
        // The pack too (packs take longer: up to two minutes).
        while t.elapsed() < Duration::from_secs(120)
            && !self.multi_loader.quit.load(Ordering::Acquire)
            && self.multi_loader.done.load(Ordering::Acquire)
                != self.shared.strings_gen.load(Ordering::Acquire)
        {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Put in an instrument the loader posted (offline: at once, and the
    /// stream chunks the voices want are read before the block renders).
    fn take_multi(&mut self, offline: bool) {
        if self.multi_mail.pending() {
            let ok = if offline {
                self.multi_mail.take_wait(&mut self.engine.multi)
            } else {
                self.multi_mail.take(&mut self.engine.multi)
            };
            if ok {
                self.engine.multi_changed();
            }
        }
    }

    fn take_sample(&mut self, offline: bool) {
        if !self.mail.pending() {
            self.fade = 1.0;
            return;
        }
        if (self.engine.busy_voices() == 0 || self.fade <= 0.0)
            && if offline {
                self.mail.take_wait(&mut self.engine.sample)
            } else {
                self.mail.take(&mut self.engine.sample)
            }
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

    fn instrument_input() -> bool {
        true
    }

    fn decode_preview(path: &std::path::Path) -> Option<(Vec<Vec<f32>>, u32)> {
        // Every format NIRUSAMPLE loads, the first ten seconds.
        let d = decode::decode_file(path, 192_000 * 10).ok()?;
        Some((d.channels, d.rate))
    }

    fn busy(&self) -> bool {
        self.player.active() || self.studio.rec.load(Ordering::Relaxed) != REC_IDLE
    }

    fn new(sample_rate: f32, max_block: usize, shared: Arc<Shared>) -> Self {
        let sr = sample_rate.max(8000.0);
        let mail = Arc::new(Mailbox::default());
        let studio = Arc::new(Studio::new(shared.clone(), sr, mail.clone()));
        let worker = studio::spawn(studio.clone());
        let loader = sample::spawn(shared.clone(), sr, mail.clone(), Some(studio.clone()));
        let multi_mail = Arc::new(Mailbox::default());
        let streamer = multi::Streamer::spawn(multi::THREAD);
        let multi_status = Arc::new(multi::Status::default());
        let multi_loader = multi::spawn(
            shared.clone(),
            sr,
            multi_mail.clone(),
            streamer.clone(),
            multi_status.clone(),
        );
        let mb = max_block.max(1);
        let mut engine = Engine::new(sr);
        engine.streamer = Some(streamer.clone());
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
            studio,
            _worker: worker,
            player: player::Player::new(sr),
            rec_buf: vec![0.0; mb * 2],
            mon: [vec![0.0; mb], vec![0.0; mb]],
            fade: 1.0,
            fade_step: 1.0 / (0.01 * sr),
            tail: 0,
            heads: [-1.0; HEADS],
            multi_mail,
            streamer,
            multi_loader,
            multi_status,
        }
    }

    fn reset(&mut self) {
        self.engine.reset();
        self.fx.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        if ctx.transport.offline {
            self.wait_offline();
        }
        // The track input arrives in l and r: the recorder and the meter
        // take it, then the instrument writes its own sound.
        let n = l.len().min(self.mon[0].len());
        let st = &self.studio;
        let rec = st.rec.load(Ordering::Relaxed);
        let monitor = st.monitor.load(Ordering::Relaxed);
        if rec != REC_IDLE || st.metering.load(Ordering::Relaxed) {
            let (mut pl, mut pr) = (0.0f32, 0.0f32);
            for i in 0..n {
                pl = pl.max(l[i].abs());
                pr = pr.max(r[i].abs());
            }
            niruaudio::shared::Meters::raise_peak(&st.in_peak[0], pl);
            niruaudio::shared::Meters::raise_peak(&st.in_peak[1], pr);
        }
        if rec != REC_IDLE && st.state_src_track() {
            for i in 0..n {
                self.rec_buf[2 * i] = l[i];
                self.rec_buf[2 * i + 1] = r[i];
            }
            st.ring.push(&self.rec_buf[..2 * n]);
        }
        if monitor {
            self.mon[0][..n].copy_from_slice(&l[..n]);
            self.mon[1][..n].copy_from_slice(&r[..n]);
        }
        l.fill(0.0);
        r.fill(0.0);
        self.take_sample(ctx.transport.offline);
        self.take_multi(ctx.transport.offline);
        if ctx.transport.offline {
            // Offline: the chunks notes want are read before they play.
            if let Some(p) = self.engine.pool() {
                niruaudio::stream::wait_filled(&p, std::time::Duration::from_secs(5));
            }
        }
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
        // The preview player and the monitored input, after the effects.
        self.player.process(&self.studio.player, l, r);
        if monitor {
            for i in 0..n {
                l[i] += self.mon[0][i];
                r[i] += self.mon[1][i];
            }
        }
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            *a = dsp::ceiling(if a.is_finite() { *a } else { 0.0 }, 0.98, 0.85);
            *b = dsp::ceiling(if b.is_finite() { *b } else { 0.0 }, 0.98, 0.85);
        }
        self.write_scope(values);
        self.tail = ((values[RELEASE] * 0.001 + Effects::tail_s(&p)) * self.sr) as u32;
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        if id == 0 {
            display::draw(id, c, rect, shared, pal);
        } else if id == ui::ID_PACKS {
            multi::page::draw(c, rect, shared, pal);
        } else if id == ui::ID_OWN {
            ownsample::page::draw(c, rect, shared, pal);
        } else {
            ui::draw(id, c, rect, shared, pal);
        }
    }
    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        if id == 0 {
            display::background(id, c, rect, pal);
        }
    }
    fn display_look(id: u32, shared: &Shared) -> u64 {
        if id == 0 {
            if let Some(s) = studio::find(shared) {
                s.metering.store(false, Ordering::Relaxed);
                s.drawn();
            }
            display::look(id, shared)
        } else if id == ui::ID_PACKS {
            multi::page::look(shared)
        } else if id == ui::ID_OWN {
            ownsample::page::look(shared)
        } else {
            ui::look(id, shared)
        }
    }
    fn display_mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
        if id == 0 {
            display::mouse(id, ev, x, y, rect, shared)
        } else if id == ui::ID_PACKS {
            multi::page::mouse(ev, x, y, rect, shared)
        } else if id == ui::ID_OWN {
            ownsample::page::mouse(ev, x, y, rect, shared)
        } else {
            ui::mouse(id, ev, x, y, rect, shared)
        }
    }
    fn display_help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        if id == 0 {
            display::help(x, y, rect, shared)
        } else if id == ui::ID_PACKS {
            multi::page::help(x, y, rect, shared)
        } else if id == ui::ID_OWN {
            ownsample::page::help(x, y, rect, shared)
        } else {
            ui::help(id, x, y, rect, shared)
        }
    }
    fn tail_samples(&self) -> u32 {
        self.tail
    }
}

niruaudio::export_plugin!(NiruSample);
