//! NIRUKEYS: playable keyboard instruments. A modelled grand and upright
//! piano, tine and reed electric pianos, a tonewheel organ with drawbars,
//! percussion, key click, scanner vibrato and a rotary speaker, and
//! synthesized tape choir, strings and flute, and the Salamander Grand
//! Piano from an optional sample pack. CLAP and VST3 (instrument).
//! See NOTES.md for the design.
pub mod display;
pub mod dsp;
pub mod engine;
pub mod flac;
pub mod fx;
pub mod organ;
pub mod params;
pub mod piano;
pub mod voice;

use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo, PluginKind};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-concert-grand.toml"),
    include_str!("../presets/03-pop-upright.toml"),
    include_str!("../presets/04-suitcase-tines.toml"),
    include_str!("../presets/05-reed-tremolo.toml"),
    include_str!("../presets/06-jazz-organ-888.toml"),
    include_str!("../presets/07-funeral-grand.toml"),
    include_str!("../presets/08-doom-organ.toml"),
    include_str!("../presets/09-sludge-reed-piano.toml"),
    include_str!("../presets/10-dirge-choir.toml"),
    include_str!("../presets/11-felt-night-piano.toml"),
    include_str!("../presets/12-frozen-tines.toml"),
    include_str!("../presets/13-abyss-tape-choir.toml"),
    include_str!("../presets/14-ghost-strings.toml"),
    include_str!("../presets/15-lost-flute.toml"),
    include_str!("../presets/16-ritual-drone-organ.toml"),
    include_str!("../presets/17-bone-upright.toml"),
    include_str!("../presets/18-chant-choir-8-s.toml"),
    include_str!("../presets/19-temple-bells-ep.toml"),
    include_str!("../presets/20-smoky-tines.toml"),
    include_str!("../presets/21-noir-bar-upright.toml"),
    include_str!("../presets/22-prog-strings-1972.toml"),
    include_str!("../presets/23-rotor-ballad-organ.toml"),
    include_str!("../presets/24-salamander-grand.toml"),
    include_str!("../presets/25-salamander-night.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUKEYS",
    slug: "nirukeys",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Keyboard instruments: modelled and sampled pianos, electric pianos, tonewheel organ and tape choir, strings and flute",
    clap_id: "io.github.nirucon.nirukeys",
    clap_features: &["instrument", "piano", "stereo"],
    vst3_cid: [
        0x4b, 0x9e, 0x21, 0xd7, 0x6c, 0x03, 0x4f, 0x58, 0xa1, 0x3d, 0xe2, 0x77, 0x90, 0x5c, 0xb8,
        0x14,
    ],
    vst3_category: "Instrument|Piano",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirukeys",
    lv2_class: "lv2:InstrumentPlugin",
};

pub const WIDTH_PX: f32 = 980.0;
pub const HEIGHT_PX: f32 = 480.0;

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let mut w: Vec<Widget> = Vec::new();
    let group = |w: &mut Vec<Widget>, x: f32, y: f32, width: f32, h: f32, label| {
        w.push(Widget::Group {
            rect: R::new(x, y, width, h),
            label,
        })
    };
    let knobs = |w: &mut Vec<Widget>,
                 x0: f32,
                 y: f32,
                 pitch: f32,
                 size: f32,
                 items: &[(usize, &'static str)]| {
        for (i, &(param, label)) in items.iter().enumerate() {
            w.push(Widget::Knob {
                param,
                x: x0 + pitch * (i as f32 + 0.5),
                y,
                size,
                label,
            });
        }
    };
    // Row 1: the screen and the playing controls.
    w.push(Widget::Display {
        rect: R::new(16.0, 58.0, 448.0, 162.0),
        id: display::MAIN,
    });
    group(&mut w, 474.0, 58.0, 490.0, 162.0, "PLAY");
    knobs(
        &mut w,
        490.0,
        104.0,
        86.0,
        34.0,
        &[
            (TONE, "Tone"),
            (DYNAMICS, "Dynamics"),
            (VEL_CURVE, "Curve"),
            (WIDTH, "Width"),
            (RELEASE_NOISE, "Rel noise"),
        ],
    );
    knobs(
        &mut w,
        490.0,
        180.0,
        86.0,
        34.0,
        &[
            (TUNE, "A4"),
            (STRETCH, "Stretch"),
            (BEND_RANGE, "Bend"),
            (POLYPHONY, "Voices"),
            (OUTPUT, "Output"),
        ],
    );
    // Row 2: the instrument.
    w.push(Widget::Switch {
        param: INSTRUMENT,
        rect: R::new(16.0, 240.0, 948.0, 26.0),
        label: "Instrument",
    });
    // Row 3: piano, EP, tremolo, tape.
    let (y3, h3) = (278.0, 94.0);
    let k3 = y3 + 50.0;
    let p = 56.0;
    let mut x = 16.0;
    group(&mut w, x, y3, 6.0 * p + 16.0, h3, "PIANO");
    knobs(
        &mut w,
        x + 8.0,
        k3,
        p,
        34.0,
        &[
            (HAMMER, "Hammer"),
            (FELT, "Felt"),
            (UNISON, "Strings"),
            (DECAY, "Decay"),
            (BODY, "Body"),
            (RESONANCE, "Resonance"),
        ],
    );
    x += 6.0 * p + 16.0 + 11.0;
    group(&mut w, x, y3, 2.0 * p + 16.0, h3, "EP");
    knobs(
        &mut w,
        x + 8.0,
        k3,
        p,
        34.0,
        &[(BARK, "Bark"), (BELL, "Bell")],
    );
    x += 2.0 * p + 16.0 + 11.0;
    group(&mut w, x, y3, 4.0 * p + 16.0, h3, "TREMOLO");
    knobs(
        &mut w,
        x + 8.0,
        k3,
        p,
        34.0,
        &[
            (TREM_MODE, "Mode"),
            (TREM_RATE, "Rate"),
            (TREM_SYNC, "Sync"),
            (TREM_DEPTH, "Depth"),
        ],
    );
    x += 4.0 * p + 16.0 + 11.0;
    let tw = 964.0 - x;
    group(&mut w, x, y3, tw, h3, "TAPE");
    knobs(
        &mut w,
        x + 8.0,
        k3,
        p,
        34.0,
        &[(TAPE_AGE, "Age"), (TAPE_WOW, "Wow")],
    );
    w.push(Widget::Toggle {
        param: TAPE_LIMIT,
        rect: R::new(
            x + 8.0 + 2.0 * p + 4.0,
            k3 - 11.0,
            tw - 2.0 * p - 24.0,
            22.0,
        ),
        label: "8 s",
    });
    // Row 4: organ drawbars, organ, amp and rotary.
    let (y4, h4) = (380.0, 94.0);
    let k4 = y4 + 50.0;
    let pd = 46.0;
    let mut x = 16.0;
    group(&mut w, x, y4, 9.0 * pd + 16.0, h4, "DRAWBARS");
    let bars: Vec<(usize, &'static str)> = (0..9).map(|d| (DRAWBAR + d, FOOTAGES[d])).collect();
    knobs(&mut w, x + 8.0, k4, pd, 30.0, &bars);
    x += 9.0 * pd + 16.0 + 10.0;
    let ow = 4.0 * p + 84.0;
    group(&mut w, x, y4, ow, h4, "ORGAN");
    knobs(
        &mut w,
        x + 8.0,
        k4,
        p,
        34.0,
        &[
            (PERC, "Perc"),
            (CLICK, "Click"),
            (VIBRATO, "Vibrato"),
            (LEAKAGE, "Leakage"),
        ],
    );
    let tx = x + 8.0 + 4.0 * p + 6.0;
    w.push(Widget::Toggle {
        param: PERC_SOFT,
        rect: R::new(tx, y4 + 22.0, 56.0, 22.0),
        label: "Soft",
    });
    w.push(Widget::Toggle {
        param: PERC_FAST,
        rect: R::new(tx, y4 + 56.0, 56.0, 22.0),
        label: "Fast",
    });
    x += ow + 10.0;
    let rw = 964.0 - x;
    group(&mut w, x, y4, rw, h4, "AMP AND ROTARY");
    knobs(
        &mut w,
        x + 8.0,
        k4,
        (rw - 16.0) / 3.0,
        34.0,
        &[(DRIVE, "Drive"), (ROTARY, "Rotary"), (SPREAD, "Spread")],
    );
    EditorSpec {
        width: WIDTH_PX,
        height: HEIGHT_PX,
        tagline: "KEYBOARD INSTRUMENTS",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruKeys {
    engine: engine::Engine,
    shared: Arc<Shared>,
    /// Loads and streams the sampled grand (stopped when dropped).
    _worker: piano::Worker,
}

impl NiruKeys {
    pub fn engine(&mut self) -> &mut engine::Engine {
        &mut self.engine
    }
}

impl Plugin for NiruKeys {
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
    fn new(sr: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let link = Arc::new(piano::Link::new(engine::POOL, piano::default_dir()));
        let worker = piano::Worker::spawn(link.clone());
        let mut engine = engine::Engine::new(sr);
        engine.attach(link);
        NiruKeys {
            engine,
            shared,
            _worker: worker,
        }
    }
    fn reset(&mut self) {
        self.engine.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.engine.process(values, &ctx.transport, ctx.notes, l, r);
        display::publish(&self.engine, &self.shared);
    }
    fn scope_len() -> usize {
        display::SLOTS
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
    fn display_help(_id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        display::help(x, y, rect, shared)
    }
    fn busy(&self) -> bool {
        self.engine.busy()
    }
    fn tail_samples(&self) -> u32 {
        // Released piano strings, the rotary and the sympathetic strings.
        // (A sampled note stays busy while it sounds.)
        (self.shared.sample_rate.get() * 4.0) as u32
    }
}

niruaudio::export_plugin!(NiruKeys);

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_sampled;
