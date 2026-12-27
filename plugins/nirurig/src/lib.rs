//! NIRURIG: a guitar rig for the NIRUX desktop. Four pedals, a modelled
//! amp (oversampled triode stages, a real tone stack per family, a power
//! amp with sag), an effects loop, a cabinet with two mics on our own
//! generated impulse responses, then modulation, delay, reverb and a room.
//! Plays NAM captures and user impulse responses too; amps and cabs are
//! data (TOML), and preset packs can add more. CLAP and VST3.
pub mod align;
pub mod amp;
pub mod cabgen;
pub mod delays;
pub mod engine;
pub mod fx;
pub mod irverb;
pub mod live;
pub mod nampedal;
pub mod packs;
pub mod params;
pub mod pedals;
pub mod synth;
pub mod timefx;
pub mod tuner;
pub mod ui;
pub mod voicing;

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
    include_str!("../presets/02-metal-mara.toml"),
    include_str!("../presets/03-metal-mess.toml"),
    include_str!("../presets/04-metal-z.toml"),
    include_str!("../presets/05-metal-black.toml"),
    include_str!("../presets/06-mercy.toml"),
    include_str!("../presets/07-fields-dist.toml"),
    include_str!("../presets/08-fields-clean.toml"),
    include_str!("../presets/09-fields-ambient.toml"),
    include_str!("../presets/10-saw-sweden.toml"),
    include_str!("../presets/11-doom-ember.toml"),
    include_str!("../presets/12-cold-wave.toml"),
    include_str!("../presets/13-velvet-crypt.toml"),
    include_str!("../presets/14-frozen-lake.toml"),
    include_str!("../presets/15-fog-bank.toml"),
    include_str!("../presets/16-runestone.toml"),
    include_str!("../presets/17-glass-drone.toml"),
    include_str!("../presets/18-drone-wall.toml"),
    include_str!("../presets/19-void.toml"),
    include_str!("../presets/20-distant-bells.toml"),
    include_str!("../presets/21-bass-goth.toml"),
    include_str!("../presets/22-bass-grind.toml"),
    include_str!("../presets/23-bass-clean-di.toml"),
    include_str!("../presets/24-bass-fuzz.toml"),
    include_str!("../presets/25-radio-voice.toml"),
    include_str!("../presets/26-industrial-vox.toml"),
    include_str!("../presets/27-megaphone.toml"),
    include_str!("../presets/28-synth-through-stack.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRURIG",
    slug: "nirurig",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Guitar rig: pedals, modelled amps, two-mic cabs and effects, with preset packs",
    clap_id: "io.github.nirucon.nirurig",
    clap_features: &["audio-effect", "distortion", "mono", "stereo"],
    vst3_cid: [
        0x4e, 0x52, 0x49, 0x47, 0x7d, 0x31, 0x4c, 0x0a, 0x9e, 0x23, 0x5b, 0xc4, 0x61, 0x8f, 0x2d,
        0x77,
    ],
    vst3_category: "Fx|Distortion",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirurig",
    lv2_class: "lv2:AmplifierPlugin",
};

pub struct NiruRig {
    shared: Arc<Shared>,
    engine: engine::Engine,
    tail: u32,
    latency: u32,
    sr: f32,
}

impl NiruRig {
    /// An instance without the loader thread: everything is built when a
    /// block needs it (offline rendering and tests).
    pub fn new_offline(sample_rate: f32, shared: Arc<Shared>) -> NiruRig {
        let sr = sample_rate.max(8000.0);
        let engine = engine::Engine::new(sr, shared.clone(), false);
        let latency = engine.latency(&shared.snapshot());
        NiruRig {
            engine,
            shared,
            tail: 0,
            latency,
            sr,
        }
    }
}

impl Plugin for NiruRig {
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
        // A preset names its pack amp, cab and captures; the user's own
        // NAM and IR files (`nam`, `ir`) stay the project's.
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
        let engine = engine::Engine::new(sr, shared.clone(), true);
        // 1.7.0 timing: the latency is known before the first block (the
        // nominal one while a capture loads), so the host compensates it
        // from the start.
        let latency = engine.latency(&shared.snapshot());
        NiruRig {
            engine,
            shared,
            tail: 0,
            latency,
            sr,
        }
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.engine.process(values, ctx, l, r);
        self.tail = self.engine.tail(values);
        // 1.7.0 timing: a change (a capture loaded at another rate than
        // the nominal one) is seen by the host after this block and
        // compensated from then on.
        self.latency = self.engine.latency(values);
        self.shared.scope[engine::SC_LATENCY].set(self.latency as f32);
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        ui::draw(id, c, rect, shared, pal);
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        ui::background(id, c, rect, pal);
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
        self.tail
    }

    fn latency(&self) -> u32 {
        self.latency
    }
}

niruaudio::export_plugin!(NiruRig);

#[cfg(test)]
mod nam_tests;
#[cfg(test)]
mod perf_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod time_tests;
#[cfg(test)]
mod v13_tests;

/// The standalone app (`niruapp`): the guitar on the audio input played
/// through the rig.
impl niruapp::AppPlugin for NiruRig {
    fn app_render(
        &mut self,
        values: &[f32],
        transport: &Transport,
        notes: &[Note],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        // No input (the output opened without one): the rig hears silence.
        l.fill(0.0);
        r.fill(0.0);
        self.app_render_input(values, transport, notes, (&[], &[]), l, r);
    }

    fn app_render_input(
        &mut self,
        values: &[f32],
        transport: &Transport,
        _notes: &[Note],
        input: (&[f32], &[f32]),
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let n = l.len().min(r.len());
        if input.0.len() >= n && input.1.len() >= n {
            l[..n].copy_from_slice(&input.0[..n]);
            r[..n].copy_from_slice(&input.1[..n]);
        }
        let ctx = Context {
            transport: *transport,
            shared: &self.shared.clone(),
            sample_rate: self.sr,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        self.process(values, &ctx, l, r);
    }

    fn app_tempo(_values: &[f32]) -> f64 {
        120.0
    }

    fn app_input() -> Option<niruapp::AppCaptureMode> {
        // A guitar on input 1 of the interface, on both sides.
        Some(niruapp::AppCaptureMode::Left)
    }

    fn restore_session(shared: &Shared, text: Option<&str>) -> bool {
        if let Some(t) = text {
            if niruaudio::plugin::load_session::<NiruRig>(shared, t) {
                return true;
            }
        }
        // A first start: the factory Init.
        if let Some(p) = FACTORY
            .first()
            .map(|t| niruaudio::preset::parse_preset(&PARAMS, t, true))
        {
            shared.apply(&p.values, &p.name, false);
        }
        false
    }
}
