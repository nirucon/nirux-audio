//! NIRUSTRIP, "VINTAGE CONSOLE": a channel strip with eight console
//! models (British class-A and VCA desks, an American discrete desk, a
//! valve broadcast desk, a 1960s rock desk, a home-studio desk, a cassette
//! portastudio and an Eastern Bloc broadcast desk): preamp and
//! transformers with level-dependent, oversampled harmonics, the desk's
//! filters and EQ, its compressor and an expander/gate, an output
//! transformer or mix-bus amp, per-instance analog tolerance and the
//! desk's own noise. For channels, groups and the mix bus.
//! See NOTES.md for the design.
pub mod display;
pub mod dsp;
pub mod dynamics;
pub mod engine;
pub mod eq;
pub mod models;
pub mod os;
pub mod params;
pub mod stage;

use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, MeterSource, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    // Drums
    include_str!("../presets/02-kick-weight.toml"),
    include_str!("../presets/03-snare-crack.toml"),
    include_str!("../presets/04-overheads-silk.toml"),
    include_str!("../presets/05-room-smash.toml"),
    include_str!("../presets/06-ritual-drum-channel.toml"),
    // Drum bus
    include_str!("../presets/07-drum-bus-glue-albion.toml"),
    include_str!("../presets/08-drum-bus-glue-regent.toml"),
    include_str!("../presets/09-drum-bus-glue-coast.toml"),
    include_str!("../presets/10-drum-bus-glue-valve.toml"),
    include_str!("../presets/11-iron-drum-hammer.toml"),
    // Vocals
    include_str!("../presets/12-warm-vocal-channel.toml"),
    include_str!("../presets/13-growl-vocal-grit.toml"),
    include_str!("../presets/14-broadcast-valve-voice.toml"),
    include_str!("../presets/15-goth-baritone.toml"),
    include_str!("../presets/16-noir-whisper.toml"),
    include_str!("../presets/17-choir-and-strings-warmth.toml"),
    // Bass
    include_str!("../presets/18-bass-di-thickener.toml"),
    include_str!("../presets/19-sludge-bass-iron.toml"),
    include_str!("../presets/20-goth-bass-pick.toml"),
    // Guitars
    include_str!("../presets/21-doom-guitar-bus.toml"),
    include_str!("../presets/22-clean-goth-guitar.toml"),
    include_str!("../presets/23-pagan-acoustic.toml"),
    // Synths
    include_str!("../presets/24-synth-bus-analog.toml"),
    include_str!("../presets/25-ambient-pad-softening.toml"),
    include_str!("../presets/26-dark-ambient-drone.toml"),
    include_str!("../presets/27-retro-dark-lead.toml"),
    include_str!("../presets/28-eighties-goth-synth.toml"),
    // Mix bus
    include_str!("../presets/29-mix-bus-glue-albion.toml"),
    include_str!("../presets/30-mix-bus-glue-regent.toml"),
    include_str!("../presets/31-mix-bus-glue-coast.toml"),
    include_str!("../presets/32-mix-bus-glue-valve.toml"),
    include_str!("../presets/33-mix-bus-iron-curtain.toml"),
    include_str!("../presets/34-master-bus-gentle.toml"),
    include_str!("../presets/35-program-eq-low-lift.toml"),
    // Character
    include_str!("../presets/36-tape-console-demo.toml"),
    include_str!("../presets/37-portastudio-grime.toml"),
    include_str!("../presets/38-lofi-noir-desk.toml"),
    include_str!("../presets/39-eastern-bloc-broadcast.toml"),
    include_str!("../presets/40-death-industrial-strip.toml"),
    include_str!("../presets/41-funeral-organ-weight.toml"),
    include_str!("../presets/42-garage-demo-channel.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUSTRIP",
    slug: "nirustrip",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Vintage console channel strip: preamp, transformers, EQ and dynamics",
    clap_id: "io.github.nirucon.nirustrip",
    clap_features: &[
        "audio-effect",
        "mixing",
        "equalizer",
        "compressor",
        "distortion",
        "stereo",
    ],
    vst3_cid: [
        0x6e, 0xec, 0x2d, 0xc6, 0x9d, 0xa9, 0xde, 0x3b, 0x10, 0xa9, 0x5f, 0xa8, 0x1b, 0xea, 0xd2,
        0xcd,
    ],
    vst3_category: "Fx|EQ|Dynamics",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirustrip",
    lv2_class: "lv2:EQPlugin",
};

pub const WIDTH: f32 = 980.0;
pub const HEIGHT: f32 = 560.0;

/// The editor layout (logical pixels): the screen and the VU meters on
/// top; the console (model, mode, order) and the preamp; the EQ and the
/// desk's parts; the dynamics and the output.
pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, size, label| Widget::Knob {
        param,
        x,
        y,
        size,
        label,
    };
    let group = |x, y, w, h, label| Widget::Group {
        rect: R::new(x, y, w, h),
        label,
    };
    let toggle = |param, x, y, w, label| Widget::Toggle {
        param,
        rect: R::new(x, y, w, 22.0),
        label,
    };
    let switch = |param, x, y, w, label| Widget::Switch {
        param,
        rect: R::new(x, y, w, 22.0),
        label,
    };
    // Rows: B console and preamp, C EQ, D dynamics and output.
    let (rb, rc, rd) = (214.0, 338.0, 454.0);
    let kb = rb + 62.0;
    let kc = rc + 56.0;
    let kd = rd + 54.0;
    let mut w = vec![
        Widget::Display {
            rect: display::RECT,
            id: display::SCREEN,
        },
        Widget::Vu {
            meter: MeterSource::Input,
            rect: R::new(642.0, 62.0, 157.0, 144.0),
            label: "Input",
        },
        Widget::Vu {
            meter: MeterSource::Output,
            rect: R::new(807.0, 62.0, 157.0, 144.0),
            label: "Output",
        },
        // The console.
        group(16.0, rb, 520.0, 116.0, "Console"),
        switch(MODE, 32.0, rb + 36.0, 236.0, "Mode"),
        switch(ORDER, 282.0, rb + 36.0, 238.0, "Order"),
        switch(MODEL, 32.0, rb + 84.0, 488.0, "Model"),
        // The preamp.
        group(546.0, rb, 418.0, 116.0, "Preamp"),
        knob(INPUT, 592.0, kb, 44.0, "Input"),
        knob(DRIVE, 664.0, kb, 44.0, "Drive"),
        knob(HPF, 730.0, kb, 36.0, "High-pass"),
        knob(LPF, 790.0, kb, 36.0, "Low-pass"),
        toggle(PHASE, 834.0, rb + 18.0, 116.0, "Phase"),
        toggle(AUTO_GAIN, 834.0, rb + 48.0, 116.0, "Auto gain"),
        toggle(QUALITY, 834.0, rb + 78.0, 116.0, "4x OS"),
        // The EQ.
        group(16.0, rc, 760.0, 108.0, "Equalizer"),
        toggle(EQ_IN, 640.0, rc + 16.0, 120.0, "EQ in"),
        toggle(EQ_MODE, 640.0, rc + 46.0, 120.0, "Program"),
        toggle(STEPPED, 640.0, rc + 76.0, 120.0, "Stepped"),
        // The desk's parts.
        group(786.0, rc, 178.0, 108.0, "Desk"),
        knob(TOLERANCE, 834.0, kc, 36.0, "Tolerance"),
        knob(UNIT, 916.0, kc, 36.0, "Unit"),
        // Dynamics.
        group(16.0, rd, 690.0, 98.0, "Dynamics"),
        toggle(COMP_IN, 580.0, rd + 18.0, 112.0, "Comp in"),
        Widget::Reduction {
            rect: R::new(588.0, rd + 64.0, 104.0, 7.0),
        },
        // Output.
        group(716.0, rd, 248.0, 98.0, "Output"),
        knob(OUTPUT, 756.0, kd, 36.0, "Output"),
        knob(NOISE, 814.0, kd, 36.0, "Noise"),
        toggle(NOISE_MODE, 852.0, rd + 40.0, 100.0, "Follow"),
    ];
    let eq_knobs: [(usize, f32, &'static str); 11] = [
        (LOW_GAIN, 48.0, "Low"),
        (LOW_FREQ, 100.0, "Low Hz"),
        (LM_GAIN, 162.0, "Lo-Mid"),
        (LM_FREQ, 214.0, "LM Hz"),
        (LM_Q, 266.0, "LM Q"),
        (HM_GAIN, 328.0, "Hi-Mid"),
        (HM_FREQ, 380.0, "HM Hz"),
        (HM_Q, 432.0, "HM Q"),
        (HIGH_GAIN, 494.0, "High"),
        (HIGH_FREQ, 546.0, "High Hz"),
        (ATTEN, 0.0, "Atten"),
    ];
    for (p, x, label) in eq_knobs {
        if p == ATTEN {
            continue;
        }
        w.push(knob(p, x, kc, 36.0, label));
    }
    let dyn_knobs: [(usize, &'static str); 10] = [
        (COMP_TYPE, "Type"),
        (THRESHOLD, "Thresh"),
        (RATIO, "Ratio"),
        (ATTACK, "Attack"),
        (RELEASE, "Release"),
        (MAKEUP, "Makeup"),
        (COMP_MIX, "Mix"),
        (SC_HPF, "SC HPF"),
        (GATE, "Gate"),
        (GATE_RANGE, "Range"),
    ];
    for (k, (p, label)) in dyn_knobs.iter().enumerate() {
        w.push(knob(*p, 50.0 + 54.0 * k as f32, kd, 34.0, label));
    }
    // Atten belongs to Program mode: next to its toggle.
    w.push(knob(ATTEN, 604.0, kc, 30.0, "Atten"));
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "VINTAGE CONSOLE",
        widgets: w,
        ..Default::default()
    }
}

/// A unit number for a new instance: different on every channel of a
/// session (a counter mixed with the clock).
fn new_unit() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let k = COUNT.fetch_add(1, Ordering::Relaxed);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() ^ d.as_secs() as u32)
        .unwrap_or(0);
    let h = dsp::hash_unit(t ^ k.wrapping_mul(0x2545_f491), k);
    1 + ((h * 0.5 + 0.5) * 98.999) as u32
}

/// Saved data word 0: the channel's unit (the low 16 bits) and, from
/// nirux-audio 0.41.0 on, `CURVE_PUSHED`: the pushed top of Drive
/// (`stage::push_db`). A state saved before (the flag absent) keeps the
/// old curve, so an existing mix sounds as it did; a new instance (a
/// fresh plugin, a default state) gets the flag.
pub const UNIT_MASK: u32 = 0xffff;
pub const CURVE_PUSHED: u32 = 1 << 16;

pub struct NiruStrip {
    engine: engine::Engine,
    sr: f32,
}

impl NiruStrip {
    /// The engine, for tests.
    pub fn engine(&self) -> &engine::Engine {
        &self.engine
    }
}

impl Plugin for NiruStrip {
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

    /// One saved word: this instance's own unit (1 to 99).
    fn data_len() -> usize {
        1
    }

    /// Presets never carry the unit: it belongs to the channel.
    fn presets_load_data() -> bool {
        false
    }

    fn editor() -> EditorSpec {
        editor_spec()
    }

    fn new(sr: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        // Filter corners assume an audio rate; very low host rates design
        // them at 8 kHz instead (stable).
        let sr = sr.max(8000.0);
        // A new instance takes its own unit, kept in the saved data (not in
        // a parameter: a plugin must not change its own parameters), so a
        // project or a state loaded later brings its own back. The Unit
        // knob (Auto by default) overrides it.
        if shared.data_get(0) == 0 {
            shared.data_set(0, new_unit() | CURVE_PUSHED);
        }
        let fallback = (shared.data_get(0) & UNIT_MASK).clamp(1, 99);
        NiruStrip {
            engine: engine::Engine::new(sr, fallback),
            sr,
        }
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        // A state loaded after creation brings its own unit.
        // A state loaded after creation brings its own unit and curve.
        let word = ctx.shared.data_get(0);
        self.engine.set_fallback_unit(word & UNIT_MASK);
        self.engine.push = word & CURVE_PUSHED != 0;
        self.engine.process(values, l, r, Some(ctx.shared));
    }

    fn scope_len() -> usize {
        engine::scope::LEN
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        if id == display::SCREEN {
            display::draw(c, rect, shared, pal);
        }
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        if id == display::SCREEN {
            display::background(c, rect, pal);
        }
    }

    fn display_look(id: u32, shared: &Shared) -> u64 {
        if id == display::SCREEN {
            display::look(shared)
        } else {
            0
        }
    }

    fn display_help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        if id == display::SCREEN {
            display::help(x, y, rect, shared)
        } else {
            None
        }
    }

    fn reduction_db(&self) -> f32 {
        self.engine.gr()
    }

    fn tail_samples(&self) -> u32 {
        (self.engine.tail_seconds() * self.sr) as u32
    }

    fn self_noise(values: &[f32]) -> bool {
        // Follow: the noise fades out with the input and the output goes
        // silent, so the host may let the plugin sleep.
        values[NOISE_MODE] as usize == NM_ALWAYS && values[NOISE] > NOISE_OFF + 0.01
    }
}

niruaudio::export_plugin!(NiruStrip);

#[cfg(test)]
mod tests;
