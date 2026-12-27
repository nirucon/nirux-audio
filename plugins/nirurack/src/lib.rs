//! NIRURACK: a rack of captured analog outboard gear for mixing. Four
//! slots in series, each a unit (a preamp, a channel strip, a
//! compressor's colour, tape, a bus or master processor) played from its
//! Neural Amp Modeler captures with Input, Drive, Output and Mix, level
//! calibrated so changing a unit or a setting does not just get louder.
//! The plugin ships without captures: the units come from rack packs on
//! the machine (`nirurack-outboard`), the user's own `.nam` files and
//! ADD FROM TONE3000. CLAP and VST3 (it loads files, so no LV2).
pub mod catalog;
pub mod engine;
pub mod models;
pub mod params;
pub mod t3k;
pub mod ui;
pub mod wire;

use engine::{Link, Slot, SlotValues, CH};
use niruaudio::dsp::db_to_gain;
use niruaudio::engines::nam::delay::Delay;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::EditorSpec;
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Note, Plugin, PluginInfo, Transport};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-wire-warmth.toml"),
    include_str!("../presets/03-vocal-vintage.toml"),
    include_str!("../presets/04-vocal-air.toml"),
    include_str!("../presets/05-vocal-chain.toml"),
    include_str!("../presets/06-vocal-tube.toml"),
    include_str!("../presets/07-bass-motown.toml"),
    include_str!("../presets/08-bass-iron.toml"),
    include_str!("../presets/09-guitar-610.toml"),
    include_str!("../presets/10-keys-shelford.toml"),
    include_str!("../presets/11-drum-bus-fatso.toml"),
    include_str!("../presets/12-drum-bus-crush.toml"),
    include_str!("../presets/13-kick-fatso.toml"),
    include_str!("../presets/14-snare-fatso.toml"),
    include_str!("../presets/15-room-smash.toml"),
    include_str!("../presets/16-mix-bus-ssl.toml"),
    include_str!("../presets/17-mix-bus-neve.toml"),
    include_str!("../presets/18-mix-bus-glue.toml"),
    include_str!("../presets/19-master-tape.toml"),
    include_str!("../presets/20-master-pultec.toml"),
    include_str!("../presets/21-master-neve.toml"),
    include_str!("../presets/22-master-big-six.toml"),
    include_str!("../presets/23-cassette.toml"),
    include_str!("../presets/24-four-track.toml"),
    include_str!("../presets/25-synth-iron.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRURACK",
    slug: "nirurack",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "A rack of captured analog outboard gear for mixing, level matched",
    clap_id: "io.github.nirucon.nirurack",
    clap_features: &["audio-effect", "mixing", "mastering", "mono", "stereo"],
    vst3_cid: [
        0x4e, 0x52, 0x41, 0x43, 0x4b, 0x10, 0x4f, 0xb1, 0x93, 0x2e, 0x6a, 0xd5, 0x0c, 0x87, 0x3b,
        0x19,
    ],
    vst3_category: "Fx|Mastering",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirurack",
    lv2_class: "lv2:UtilityPlugin",
};

/// A gain that follows its target per sample.
#[derive(Clone, Copy, Debug)]
struct Glide {
    v: f32,
    t: f32,
}

impl Glide {
    #[inline]
    fn next(&mut self, k: f32) -> f32 {
        self.v += k * (self.t - self.v);
        if (self.v - self.t).abs() < 1e-7 {
            self.v = self.t;
        }
        self.v
    }
}

pub struct NiruRack {
    shared: Arc<Shared>,
    link: Arc<Link>,
    slots: Vec<Slot>,
    sr: f32,
    latency: u32,
    k: f32,
    output: Glide,
    /// Compare: the dry signal's share, the level match (linear) and the
    /// mean squares it is made from.
    cmp: Glide,
    matched: Glide,
    ms_wet: f64,
    ms_dry: f64,
    started: bool,
    cmp_delay: [Delay; 2],
    dry: [Vec<f32>; 2],
    cpu: [f32; params::SLOTS],
    cpu_total: f32,
}

impl NiruRack {
    /// The slots (tests).
    pub fn slot(&self, s: usize) -> &Slot {
        &self.slots[s]
    }

    /// The loader's side of this instance (tests and tools).
    pub fn link(&self) -> &Arc<Link> {
        &self.link
    }

    /// Whether every slot plays what its text slots ask for.
    pub fn settled(&self) -> bool {
        self.link.is_settled() && !self.link.mail.iter().any(|m| m.pending())
    }

    fn run(&mut self, values: &[f32], offline: bool, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        self.dry[0][..n].copy_from_slice(&l[..n]);
        self.dry[1][..n].copy_from_slice(&r[..n]);
        let sr = self.sr;
        let mut lat = 0usize;
        let mut total = std::time::Duration::ZERO;
        for s in 0..params::SLOTS {
            let v = SlotValues::of(values, s);
            let st = self.shared.scope[engine::sc(s, engine::SL_STATUS)].get();
            let slot = &mut self.slots[s];
            slot.has_unit = st != engine::ST_EMPTY;
            let t0 = std::time::Instant::now();
            slot.process(&v, &mut l[..n], &mut r[..n], &self.link.mail[s], offline);
            let dt = t0.elapsed();
            total += dt;
            lat += slot.latency;
            let pct = 100.0 * dt.as_secs_f32() / (n as f32 / sr).max(1e-9);
            self.cpu[s] += 0.05 * (pct - self.cpu[s]);
            self.shared.scope[engine::sc(s, engine::SL_CPU)].set(self.cpu[s]);
            self.shared.scope[engine::sc(s, engine::SL_LATENCY)].set(slot.latency as f32);
        }
        let pct = 100.0 * total.as_secs_f32() / (n as f32 / sr).max(1e-9);
        self.cpu_total += 0.05 * (pct - self.cpu_total);
        self.shared.scope[engine::SC_CPU].set(self.cpu_total);
        self.latency = lat as u32;
        self.shared.scope[engine::SC_LATENCY].set(lat as f32);
        // The rack's output level.
        self.output.t = db_to_gain(values.get(OUTPUT).copied().unwrap_or(0.0));
        if !self.started {
            self.output.v = self.output.t;
        }
        let k = self.k;
        for i in 0..n {
            let g = self.output.next(k);
            l[i] *= g;
            r[i] *= g;
        }
        // Compare: the dry signal, delayed like the rack and level matched
        // to it, crossfaded in 10 ms.
        let lat = lat.min(engine::MAX_DELAY);
        let [dl, dr] = &mut self.dry;
        self.cmp_delay[0].run(lat, &mut dl[..n]);
        self.cmp_delay[1].run(lat, &mut dr[..n]);
        let (mut w, mut d) = (0.0f64, 0.0f64);
        for i in 0..n {
            w += (l[i] as f64).powi(2) + (r[i] as f64).powi(2);
            d += (dl[i] as f64).powi(2) + (dr[i] as f64).powi(2);
        }
        let a = (-(n as f64) / (1.5 * sr as f64)).exp();
        self.ms_wet = a * self.ms_wet + (1.0 - a) * w / (2 * n.max(1)) as f64;
        self.ms_dry = a * self.ms_dry + (1.0 - a) * d / (2 * n.max(1)) as f64;
        if self.ms_wet > 1e-10 && self.ms_dry > 1e-10 {
            let m = (self.ms_wet / self.ms_dry).sqrt() as f32;
            self.matched.t = m.clamp(db_to_gain(-24.0), db_to_gain(24.0));
        }
        self.cmp.t = if values.get(COMPARE).copied().unwrap_or(0.0) >= 0.5 {
            1.0
        } else {
            0.0
        };
        if !self.started {
            self.cmp.v = self.cmp.t;
            self.matched.v = self.matched.t;
            self.started = true;
        }
        if self.cmp.v != 0.0 || self.cmp.t != 0.0 {
            for i in 0..n {
                let c = self.cmp.next(k);
                let g = self.matched.next(k * 0.05);
                l[i] += c * (dl[i] * g - l[i]);
                r[i] += c * (dr[i] * g - r[i]);
            }
        } else {
            for _ in 0..n {
                self.matched.next(k * 0.05);
            }
        }
        self.shared.scope[engine::SC_MATCH].set(20.0 * self.matched.v.max(1e-9).log10());
    }
}

impl Drop for NiruRack {
    fn drop(&mut self) {
        engine::unregister(&self.link);
    }
}

impl Plugin for NiruRack {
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
        ui::editor_spec()
    }

    fn strings() -> &'static [&'static str] {
        STRINGS
    }

    fn preset_strings() -> &'static [usize] {
        PRESET_STRINGS
    }

    fn scope_len() -> usize {
        engine::SCOPE_LEN
    }

    fn lv2() -> bool {
        false
    }

    fn new(sample_rate: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let sr = sample_rate.max(8000.0);
        let link = Link::new(shared.clone(), sr);
        // Everything the text slots name is built here, before the first
        // block: a render (or the gate) plays it from the first sample.
        let built = engine::build_now(&link);
        let mut slots: Vec<Slot> = (0..params::SLOTS).map(|_| Slot::new(sr)).collect();
        let mut latency = 0;
        for (s, (slot, m)) in slots.iter_mut().zip(built).enumerate() {
            slot.has_unit =
                shared.scope[engine::sc(s, engine::SL_STATUS)].get() != engine::ST_EMPTY;
            slot.latency = match &m {
                Some(m) => m.latency,
                None if slot.has_unit => engine::slot_latency(sr),
                None => 0,
            };
            latency += slot.latency;
            slot.set_now(m);
        }
        engine::register(&link);
        NiruRack {
            shared,
            link,
            slots,
            sr,
            latency: latency as u32,
            k: 1.0 - (-1.0 / (0.01 * sr)).exp(),
            output: Glide { v: 1.0, t: 1.0 },
            cmp: Glide { v: 0.0, t: 0.0 },
            matched: Glide { v: 1.0, t: 1.0 },
            ms_wet: 0.0,
            ms_dry: 0.0,
            started: false,
            cmp_delay: [Delay::new(engine::MAX_DELAY), Delay::new(engine::MAX_DELAY)],
            dry: [vec![0.0; CH], vec![0.0; CH]],
            cpu: [0.0; params::SLOTS],
            cpu_total: 0.0,
        }
    }

    fn reset(&mut self) {
        for s in &mut self.slots {
            s.reset();
        }
        for d in &mut self.cmp_delay {
            d.reset();
        }
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        let offline = ctx.transport.offline;
        if offline {
            // Rendering faster than real time: what the text slots name
            // comes in at the same sample in every render.
            let link = self.link.clone();
            niruaudio::settle::wait(|| link.is_settled());
        }
        let n = l.len().min(r.len());
        let mut at = 0;
        while at < n {
            let e = (at + CH).min(n);
            self.run(values, offline, &mut l[at..e], &mut r[at..e]);
            at = e;
        }
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        ui::draw(id, c, rect, shared, pal);
    }

    fn display_look(id: u32, shared: &Shared) -> u64 {
        ui::look(id, shared)
    }

    fn display_mouse(
        id: u32,
        ev: niruaudio::gui::editor::MouseEvent,
        x: f32,
        y: f32,
        rect: R,
        shared: &Shared,
    ) -> bool {
        ui::mouse(id, ev, x, y, rect, shared)
    }

    fn display_key(ev: &niruaudio::gui::keys::KeyEvent, shared: &Shared) -> bool {
        ui::key(ev, shared)
    }

    fn display_help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        ui::help(id, x, y, rect, shared)
    }

    fn frame_rate(_shared: &Shared) -> u32 {
        30
    }

    fn tail_samples(&self) -> u32 {
        self.latency
    }

    fn latency(&self) -> u32 {
        self.latency
    }
}

niruaudio::export_plugin!(NiruRack);

/// The standalone app (`niruapp`): the audio input through the rack.
impl niruapp::AppPlugin for NiruRack {
    fn app_render(
        &mut self,
        values: &[f32],
        transport: &Transport,
        notes: &[Note],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        l.fill(0.0);
        r.fill(0.0);
        self.app_render_input(values, transport, notes, (&[], &[]), l, r);
    }

    fn app_render_input(
        &mut self,
        values: &[f32],
        transport: &Transport,
        notes: &[Note],
        input: (&[f32], &[f32]),
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let n = l.len().min(r.len());
        if input.0.len() >= n && input.1.len() >= n {
            l[..n].copy_from_slice(&input.0[..n]);
            r[..n].copy_from_slice(&input.1[..n]);
        }
        let shared = self.shared.clone();
        let ctx = Context {
            transport: *transport,
            shared: &shared,
            sample_rate: self.sr,
            notes,
            block_offset: 0,
            sidechain: None,
        };
        self.process(values, &ctx, l, r);
    }

    fn app_tempo(_values: &[f32]) -> f64 {
        120.0
    }

    fn app_input() -> Option<niruapp::AppCaptureMode> {
        Some(niruapp::AppCaptureMode::Stereo)
    }

    fn restore_session(shared: &Shared, text: Option<&str>) -> bool {
        if let Some(t) = text {
            if niruaudio::plugin::load_session::<NiruRack>(shared, t) {
                return true;
            }
        }
        if let Some(p) = FACTORY
            .first()
            .map(|t| niruaudio::preset::parse_preset(&PARAMS, t, true))
        {
            shared.apply(&p.values, &p.name, false);
        }
        false
    }
}

#[cfg(test)]
mod tests;
