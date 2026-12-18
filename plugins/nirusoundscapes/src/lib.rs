//! NIRUSOUNDSCAPES: dark choirs, strings and soundscapes.
//!
//! An ensemble instrument, everything synthesized: a choir of formant
//! voices (men, women, mixed, monks, ghosts) with morphing vowels, breath,
//! a throat undertone and overtone singing; a string section of bowed
//! voices with wooden bodies, bow noise, sul ponticello, tremolo,
//! spiccato and divisi; low brass swells; a texture of wind, rumble,
//! cavern air or embers; and its own hall. Every singer and player is a
//! voice of its own with its own detune, vibrato and timing, so a chord
//! sounds like people, not like an oscillator. CLAP and VST3.
pub mod display;
pub use niruaudio::engines::ensemble::dsp;
pub use niruaudio::engines::ensemble::engine;
pub use niruaudio::engines::ensemble::fx;
pub use niruaudio::engines::ensemble::params;
pub use niruaudio::engines::ensemble::tables;
#[cfg(test)]
mod tests;

use engine::Engine;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, MeterSource, Widget};
use niruaudio::hw::{knob, HwKnob};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo, PluginKind};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub use params::PARAMS;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-monastery.toml"),
    include_str!("../presets/03-funeral-choir.toml"),
    include_str!("../presets/04-black-mass.toml"),
    include_str!("../presets/05-ghost-choir.toml"),
    include_str!("../presets/06-throat-chant.toml"),
    include_str!("../presets/07-vespers-in-ash.toml"),
    include_str!("../presets/08-sunken-abbey.toml"),
    include_str!("../presets/09-ossuary-hymn.toml"),
    include_str!("../presets/10-cold-cloister.toml"),
    include_str!("../presets/11-basso-profundo.toml"),
    include_str!("../presets/12-dread-cellos.toml"),
    include_str!("../presets/13-requiem-strings.toml"),
    include_str!("../presets/14-sul-ponticello-fear.toml"),
    include_str!("../presets/15-war-strings-ostinato.toml"),
    include_str!("../presets/16-bone-spiccato.toml"),
    include_str!("../presets/17-tremolo-storm.toml"),
    include_str!("../presets/18-basses-of-the-pit.toml"),
    include_str!("../presets/19-cluster-lament.toml"),
    include_str!("../presets/20-ashen-adagio.toml"),
    include_str!("../presets/21-slaughter-hymn.toml"),
    include_str!("../presets/22-iron-requiem.toml"),
    include_str!("../presets/23-martial-choir-and-strings.toml"),
    include_str!("../presets/24-foundry-chorale.toml"),
    include_str!("../presets/25-bunker-liturgy.toml"),
    include_str!("../presets/26-rust-cathedral.toml"),
    include_str!("../presets/27-steel-procession.toml"),
    include_str!("../presets/28-void-cathedral.toml"),
    include_str!("../presets/29-abyssal-hymn.toml"),
    include_str!("../presets/30-lightless-sea.toml"),
    include_str!("../presets/31-catacomb-air.toml"),
    include_str!("../presets/32-distant-rite.toml"),
    include_str!("../presets/33-black-horizon.toml"),
    include_str!("../presets/34-ash-nebula.toml"),
    include_str!("../presets/35-throat-spirit.toml"),
    include_str!("../presets/36-frost-choir.toml"),
    include_str!("../presets/37-northern-rite.toml"),
    include_str!("../presets/38-ancestor-fire.toml"),
    include_str!("../presets/39-birch-grove-chant.toml"),
    include_str!("../presets/40-horn-of-the-fells.toml"),
    include_str!("../presets/41-raven-circle.toml"),
    include_str!("../presets/42-tape-choir-1983.toml"),
    include_str!("../presets/43-cathedral-pad.toml"),
    include_str!("../presets/44-velvet-crypt-strings.toml"),
    include_str!("../presets/45-moonlit-chapel.toml"),
    include_str!("../presets/46-widow-s-veil.toml"),
    include_str!("../presets/47-cold-wave-strings.toml"),
    include_str!("../presets/48-under-the-floor.toml"),
    include_str!("../presets/49-whispering-walls.toml"),
    include_str!("../presets/50-sanatorium.toml"),
    include_str!("../presets/51-breathing-dark.toml"),
    include_str!("../presets/52-red-room-strings.toml"),
    include_str!("../presets/53-hymn-for-the-hanged.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUSOUNDSCAPES",
    slug: "nirusoundscapes",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Dark choirs, orchestral strings, brass swells and soundscapes, all synthesized",
    clap_id: "io.github.nirucon.nirusoundscapes",
    clap_features: &["instrument", "synthesizer", "ambient", "stereo"],
    vst3_cid: [
        0x45, 0xc8, 0x57, 0x59, 0xd9, 0x80, 0xa1, 0xba, 0xf1, 0xe6, 0xf8, 0xac, 0x78, 0xf1, 0xaf,
        0xe0,
    ],
    vst3_category: "Instrument|Synth",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirusoundscapes",
    lv2_class: "lv2:InstrumentPlugin",
};

pub const WIDTH_PX: f32 = 980.0;
pub const HEIGHT_PX: f32 = 560.0;
/// The section screen.
pub const SCREEN: R = R::new(16.0, 62.0, 756.0, 150.0);

/// A group with one row of knobs; returns the right edge.
#[allow(clippy::too_many_arguments)]
fn group(
    w: &mut Vec<Widget>,
    x: f32,
    y: f32,
    h: f32,
    pitch: f32,
    size: f32,
    label: &'static str,
    knobs: &[(usize, &'static str)],
    extra: f32,
) -> f32 {
    let width = 16.0 + pitch * knobs.len() as f32 + extra;
    w.push(Widget::Group {
        rect: R::new(x, y, width, h),
        label,
    });
    let ky = y + if size > 40.0 { 64.0 } else { 52.0 };
    for (c, (p, l)) in knobs.iter().enumerate() {
        w.push(Widget::Knob {
            param: *p,
            x: x + 8.0 + pitch * (c as f32 + 0.5),
            y: ky,
            size,
            label: l,
        });
    }
    x + width
}

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let mut w = vec![
        Widget::Display {
            rect: SCREEN,
            id: display::MAIN,
        },
        Widget::Vu {
            meter: MeterSource::Output,
            rect: R::new(780.0, 62.0, 184.0, 150.0),
            label: "Output",
        },
    ];
    // Row 1: the choir and the strings.
    let (y, h) = (222.0, 110.0);
    let x = group(
        &mut w,
        16.0,
        y,
        h,
        66.0,
        44.0,
        "CHOIR",
        &[
            (CHOIR, "Level"),
            (CHOIR_TYPE, "Voices"),
            (VOWEL, "Vowel"),
            (BREATH, "Breath"),
            (THROAT, "Throat"),
            (OVERTONE, "Overtone"),
            (CHOIR_OCT, "Octave"),
        ],
        0.0,
    );
    group(
        &mut w,
        x + 8.0,
        y,
        h,
        63.0,
        44.0,
        "STRINGS",
        &[
            (STRINGS, "Level"),
            (ARTIC, "Bowing"),
            (SECTION, "Section"),
            (BOW, "Bow"),
            (PONTI, "Ponticello"),
            (STR_TONE, "Tone"),
            (STR_OCT, "Octave"),
        ],
        0.0,
    );
    // Row 2: brass, texture and the ensemble.
    let y = 340.0;
    let x = group(
        &mut w,
        16.0,
        y,
        h,
        62.0,
        44.0,
        "BRASS",
        &[
            (BRASS, "Level"),
            (BRASS_TONE, "Brassy"),
            (BRASS_OCT, "Octave"),
        ],
        0.0,
    );
    let x = group(
        &mut w,
        x + 8.0,
        y,
        h,
        62.0,
        44.0,
        "TEXTURE",
        &[(TEXTURE, "Level"), (TEX_KIND, "Kind"), (TEX_TONE, "Tone")],
        0.0,
    );
    group(
        &mut w,
        x + 8.0,
        y,
        h,
        64.0,
        44.0,
        "ENSEMBLE",
        &[
            (ENSEMBLE, "Size"),
            (SPREAD, "Spread"),
            (SCATTER, "Scatter"),
            (VIBRATO, "Vibrato"),
            (VIB_RATE, "Vib Rate"),
            (CLUSTER, "Cluster"),
            (MOTION, "Motion"),
            (WIDTH, "Width"),
        ],
        0.0,
    );
    // Row 3: playing, the hall and the output.
    let (y, h) = (458.0, 94.0);
    let x = group(
        &mut w,
        16.0,
        y,
        h,
        52.0,
        30.0,
        "PLAY",
        &[
            (MODE, "Mode"),
            (GLIDE, "Glide"),
            (CHORD, "Chord"),
            (ATTACK, "Attack"),
            (RELEASE, "Release"),
            (VELOCITY, "Velocity"),
            (DYNAMICS, "Dynamics"),
            (WHEEL, "Wheel"),
        ],
        64.0,
    );
    w.push(Widget::Toggle {
        param: HOLD,
        rect: R::new(x - 64.0, y + 40.0, 56.0, 24.0),
        label: "Hold",
    });
    let x = group(
        &mut w,
        x + 8.0,
        y,
        h,
        52.0,
        30.0,
        "HALL",
        &[
            (SPACE, "Space"),
            (ROOM, "Size"),
            (DECAY, "Decay"),
            (SPACE_TONE, "Tone"),
        ],
        0.0,
    );
    let ow = WIDTH_PX - 16.0 - (x + 8.0);
    group(
        &mut w,
        x + 8.0,
        y,
        h,
        (ow - 16.0) / 4.0,
        30.0,
        "OUTPUT",
        &[
            (DRIVE, "Drive"),
            (DARKNESS, "Dark"),
            (AGE, "Age"),
            (OUTPUT, "Level"),
        ],
        0.0,
    );
    EditorSpec {
        width: WIDTH_PX,
        height: HEIGHT_PX,
        tagline: "DARK CHOIRS AND STRINGS",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruSoundscapes {
    pub engine: Engine,
    shared: Arc<Shared>,
}

/// The eight hardware knobs (CC 70 to 77, `niruaudio::hw`): the four
/// sections' levels, Motion, Space, Darkness and the output.
pub static HW_KNOBS: [HwKnob; 8] = [
    knob(CHOIR, "Choir"),
    knob(STRINGS, "Strings"),
    knob(BRASS, "Brass"),
    knob(TEXTURE, "Texture"),
    knob(MOTION, "Motion"),
    knob(SPACE, "Space"),
    knob(DARKNESS, "Darkness"),
    knob(OUTPUT, "Output"),
];

impl Plugin for NiruSoundscapes {
    fn hw_knobs() -> &'static [HwKnob] {
        &HW_KNOBS
    }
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
    fn scope_len() -> usize {
        display::SLOTS
    }
    fn new(sr: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        NiruSoundscapes {
            engine: Engine::new(sr.max(8000.0)),
            shared,
        }
    }
    fn reset(&mut self) {
        self.engine.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.engine.process(values, ctx.notes, l, r);
        display::publish(&self.engine, &self.shared);
    }
    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        display::draw(id, c, rect, shared, pal);
    }
    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        display::draw_background(id, c, rect, pal);
    }
    fn display_look(id: u32, shared: &Shared) -> u64 {
        display::look(id, shared)
    }
    fn display_help(_id: u32, x: f32, y: f32, rect: R, _shared: &Shared) -> Option<String> {
        display::help(x, y, rect)
    }
    fn tail_samples(&self) -> u32 {
        (self.engine.tail_s * self.engine.sample_rate()).min(u32::MAX as f32 / 2.0) as u32
    }
}

niruaudio::export_plugin!(NiruSoundscapes);
