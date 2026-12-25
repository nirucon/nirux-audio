//! NIRUDAMB ("niru dark ambient"): a dark ambient scene console.
//!
//! Six channels, each a source (a drone, a choir, strings, low brass, bowed
//! metal, sub and tremor, six textures or your own sample) with its own
//! strip (filter, drive, tape, pan, fader, two sends, mute and solo), a key
//! range and a play mode, wandering slowly with Evolve. A master bus with a
//! tempo delay, a large dark reverb, modulation, distortion, a synced sweep
//! and tremolo, tape and the Darkness macro. Eight scenes per patch that
//! morph over bars, keyswitches, MIDI learn, program changes and set lists
//! for playing a whole set live, in a DAW or as the standalone app.
//! CLAP and VST3 instrument; main stereo out plus one stereo out per
//! channel. The engines are the suite's own (see `niruaudio::engines`).
pub use niruaudio::audiofile;
pub use niruaudio::engines::{ambience, sampler, stretch};
pub use niruio::clockin;
pub mod app;
pub mod channel;
pub mod chop;
pub mod damb;
pub mod descent;
pub mod fx;
pub mod harmony;
pub mod kit;
pub mod live;
pub mod looper;
pub mod master;
pub mod masterfx;
pub mod names;
pub mod params;
pub mod pulse;
pub mod register;
pub mod ritual;
pub mod routing;
pub mod stems;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests019;
#[cfg(test)]
mod tests_021;
#[cfg(test)]
mod tests_021_fx;
#[cfg(test)]
mod tests_021_kit;
#[cfg(test)]
mod tests_021_stems;
#[cfg(test)]
mod tests_022;
#[cfg(test)]
mod tests_023_amb;
#[cfg(test)]
mod tests_023_dark;
#[cfg(test)]
mod tests_023_kit;
#[cfg(test)]
mod tests_023_loop;
#[cfg(test)]
mod tests_023_reg;
#[cfg(test)]
mod tests_024_notes;
#[cfg(test)]
mod tests_fix;
#[cfg(test)]
mod tests_p2_a;
#[cfg(test)]
mod tests_p2_b;
#[cfg(test)]
mod tests_p2_c;
#[cfg(test)]
mod tests_p2_d;
#[cfg(test)]
mod tests_p2_e;
#[cfg(test)]
mod tests_pulse;
#[cfg(test)]
mod tests_routing;
pub mod texture;
pub mod ui;
pub mod ui2;
pub mod ui_kit;
pub mod ui_memory;
pub mod ui_pulse;
pub mod ui_ritual;
pub mod undo;

use damb::Damb;
use live::Handoff;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::{MouseEvent, ALL_PAGES};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::hw::{self as hw, HwKnob};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{AuxBus, Context, Plugin, PluginInfo, PluginKind};
use niruaudio::shared::Shared;
use params::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub use params::PARAMS;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-blood-altar.toml"),
    include_str!("../presets/03-bone-procession.toml"),
    include_str!("../presets/04-ossuary-rite.toml"),
    include_str!("../presets/05-black-mass-drone.toml"),
    include_str!("../presets/06-event-horizon.toml"),
    include_str!("../presets/07-sunless-void.toml"),
    include_str!("../presets/08-dead-satellite.toml"),
    include_str!("../presets/09-nebula-prayer.toml"),
    include_str!("../presets/10-solar-wind.toml"),
    include_str!("../presets/11-astral-tide.toml"),
    include_str!("../presets/12-hall-of-mirrors.toml"),
    include_str!("../presets/13-rain-on-the-precinct.toml"),
    include_str!("../presets/14-night-shift.toml"),
    include_str!("../presets/15-smoke-and-neon.toml"),
    include_str!("../presets/16-foundry-hymn.toml"),
    include_str!("../presets/17-chain-gang.toml"),
    include_str!("../presets/18-reactor-floor.toml"),
    include_str!("../presets/19-pump-station.toml"),
    include_str!("../presets/20-cistern-mass.toml"),
    include_str!("../presets/21-vaulted-dark.toml"),
    include_str!("../presets/22-crypt-choir.toml"),
    include_str!("../presets/23-polar-station.toml"),
    include_str!("../presets/24-ice-shelf.toml"),
    include_str!("../presets/25-whiteout.toml"),
    include_str!("../presets/26-live-opening.toml"),
    include_str!("../presets/27-live-descent.toml"),
    include_str!("../presets/28-live-ritual-peak.toml"),
    include_str!("../presets/29-live-afterglow.toml"),
    include_str!("../presets/30-live-coda.toml"),
    include_str!("../presets/31-live-input.toml"),
    include_str!("../presets/32-live-resample.toml"),
    include_str!("../presets/33-grain-reliquary.toml"),
    include_str!("../presets/34-abyssal-psalm.toml"),
    include_str!("../presets/35-iron-lung.toml"),
    include_str!("../presets/36-throat-of-the-earth.toml"),
    include_str!("../presets/37-backward-liturgy.toml"),
    include_str!("../presets/38-frozen-hymn.toml"),
    include_str!("../presets/39-ring-of-saturn.toml"),
    include_str!("../presets/40-folded-dark.toml"),
    include_str!("../presets/41-rusted-psalter.toml"),
    include_str!("../presets/42-distant-signal.toml"),
    include_str!("../presets/43-cathedral-breath.toml"),
    include_str!("../presets/44-heartbeat-chamber.toml"),
    include_str!("../presets/45-ritual-fire.toml"),
    include_str!("../presets/46-procession-of-bones.toml"),
    include_str!("../presets/47-foundry-clock.toml"),
    include_str!("../presets/48-pressure-pump.toml"),
    include_str!("../presets/49-precinct-tape.toml"),
    include_str!("../presets/50-smoke-room-shuffle.toml"),
    include_str!("../presets/51-distant-thunder.toml"),
    include_str!("../presets/52-orbit-polymeter.toml"),
    include_str!("../presets/53-ceremony-of-ash.toml"),
    include_str!("../presets/54-rust-gale-vigil.toml"),
    include_str!("../presets/55-drowned-relay.toml"),
    include_str!("../presets/56-tin-roof-requiem.toml"),
    include_str!("../presets/57-grotto-of-echoes.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUDAMB",
    slug: "nirudamb",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Dark ambient scene console: six layered channels, scenes and live sets",
    clap_id: "io.github.nirucon.nirudamb",
    clap_features: &["instrument", "synthesizer", "ambient", "stereo"],
    vst3_cid: [
        0x4e, 0x9d, 0x2a, 0x71, 0xb3, 0x5c, 0x48, 0x0f, 0x96, 0xe2, 0x17, 0xac, 0x5b, 0x83, 0xd4,
        0x6a,
    ],
    vst3_category: "Instrument|Synth",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirudamb",
    lv2_class: "lv2:InstrumentPlugin",
};

pub const WIDTH_PX: f32 = 980.0;
pub const HEIGHT_PX: f32 = 560.0;
pub const TABS: R = R::new(28.0, 62.0, 924.0, 24.0);
/// The body under the tabs.
pub const BODY: R = R::new(0.0, 92.0, 980.0, 468.0);
/// The wooden cheeks either side of the panel.
pub const CHEEK_W: f32 = 22.0;

pub const PAGES_PLUGIN: &[&str] = &[
    "MIX", "CH 1", "CH 2", "CH 3", "CH 4", "CH 5", "CH 6", "MASTER", "SCENES", "INPUT", "MIDI",
    "PULSE", "P.FX", "KIT", "RITUAL", "LOOPS", "DESCENT",
];
pub const PAGES_APP: &[&str] = &[
    "MIX", "CH 1", "CH 2", "CH 3", "CH 4", "CH 5", "CH 6", "MASTER", "SCENES", "INPUT", "MIDI",
    "PULSE", "P.FX", "KIT", "RITUAL", "LOOPS", "DESCENT", "LIVE", "SETUP",
];
pub const PAGE_MIX: u8 = 0;
pub const PAGE_MASTER: u8 = 7;
pub const PAGE_SCENES: u8 = 8;
pub const PAGE_INPUT: u8 = 9;
pub const PAGE_MIDI: u8 = 10;
pub const PAGE_PULSE: u8 = 11;
pub const PAGE_PULSE_FX: u8 = 12;
/// 0.23: the PULSE kit's pads (names, samples, edits, kits, chop).
pub const PAGE_KIT: u8 = 13;
pub const PAGE_RITUAL: u8 = 14;
pub const PAGE_LOOPS: u8 = 15;
pub const PAGE_DESCENT: u8 = 16;
pub const PAGE_LIVE: u8 = 17;
pub const PAGE_SETUP: u8 = 18;
/// The scope slot holding the current page.
pub const SCOPE_PAGE: usize = damb::scope::LEN;
pub const SCOPE_LEN: usize = damb::scope::END;

/// Set by the standalone app before the editor is made: adds the LIVE and
/// SETUP pages.
pub static STANDALONE: AtomicBool = AtomicBool::new(false);

/// The app's first sound: a set list (`set`, a path) asked for on the
/// command line plays its first patch (the last session is not loaded);
/// otherwise the last session (`session`, its saved state); without one
/// (a fresh start) the factory bank's first patch, Init ("the plain
/// starting point"), with the Patch parameter on it so the LCD, LIVE and
/// the patch arrows agree. True when the engine should load the bank's
/// first patch as the bank arrives (`Damb::load_on_bank`).
pub fn app_start(shared: &Shared, session: Option<&str>, set: Option<&str>) -> bool {
    if let Some(set) = set {
        shared.set_string(params::STR_SET, set);
        shared.set(params::PATCH, 0.0);
        return true;
    }
    if let Some(text) = session {
        if niruaudio::plugin::load_state::<NiruDamb>(shared, text) {
            return false;
        }
    }
    if let Some(t) = NiruDamb::factory_presets().first() {
        let p = niruaudio::preset::parse_preset(&params::PARAMS, t, true);
        shared.apply(&p.values, &p.name, false);
        if let Some(d) = &p.data {
            shared.set_data_hex(d);
        }
    }
    shared.set(params::PATCH, 0.0);
    true
}

type Add<'a> = &'a mut dyn FnMut(Widget, u8);

fn knob(add: Add, p: usize, x: f32, y: f32, size: f32, label: &'static str, page: u8) {
    add(
        Widget::Knob {
            param: p,
            x,
            y,
            size,
            label,
        },
        page,
    );
}

/// A row of knobs in a group frame.
#[allow(clippy::too_many_arguments)]
fn knob_group(
    add: Add,
    x: f32,
    y: f32,
    w: f32,
    label: &'static str,
    items: &[(usize, &'static str)],
    size: f32,
    page: u8,
) {
    add(
        Widget::Group {
            rect: R::new(x, y, w, 104.0),
            label,
        },
        page,
    );
    let pitch = w / items.len() as f32;
    for (i, (p, l)) in items.iter().enumerate() {
        knob(
            add,
            *p,
            x + pitch * (i as f32 + 0.5),
            y + 54.0,
            size,
            l,
            page,
        );
    }
}

const CH_TITLES: [&str; CHANNELS] = [
    "CHANNEL 1",
    "CHANNEL 2",
    "CHANNEL 3",
    "CHANNEL 4",
    "CHANNEL 5",
    "CHANNEL 6",
];

fn channel_page(add: Add, c: usize) {
    let page = 1 + c as u8;
    let x0 = CHEEK_W + 10.0;
    let wfull = WIDTH_PX - 2.0 * x0;
    // Source row: the source, the voice (named per source), the sample.
    add(
        Widget::Group {
            rect: R::new(x0, 100.0, wfull, 92.0),
            label: CH_TITLES[c],
        },
        page,
    );
    add(
        Widget::Switch {
            param: ch(c, C_SOURCE),
            rect: R::new(x0 + 12.0, 126.0, 560.0, 24.0),
            label: "",
        },
        page,
    );
    add(
        Widget::Display {
            rect: R::new(x0 + 12.0, 158.0, 560.0, 26.0),
            id: ui::VOICE + c as u32,
        },
        page,
    );
    add(
        Widget::File {
            slot: STR_SAMPLE + c,
            rect: R::new(x0 + 588.0, 126.0, wfull - 600.0, 26.0),
            label: "Sample",
            exts: &["wav"],
            library: "samples",
            link: None,
        },
        page,
    );
    let y = 200.0;
    let sound_w = wfull * 0.58 - 4.0;
    knob_group(
        add,
        x0,
        y,
        sound_w,
        "SOUND",
        &[
            (ch(c, C_PITCH), "Pitch"),
            (ch(c, C_CHARACTER), "Character"),
            (ch(c, C_MOTION), "Motion"),
            (ch(c, C_EVOLVE), "Evolve"),
            (ch(c, C_ATTACK), "Attack"),
            (ch(c, C_RELEASE), "Release"),
            (cx(c, CX_STRETCH), "Stretch"),
        ],
        38.0,
        page,
    );
    knob_group(
        add,
        x0 + sound_w + 8.0,
        y,
        wfull - sound_w - 8.0,
        "TONE",
        &[
            (ch(c, C_LOWCUT), "Low Cut"),
            (ch(c, C_CUTOFF), "Filter"),
            (ch(c, C_DRIVE), "Drive"),
            (ch(c, C_TAPE), "Tape"),
        ],
        38.0,
        page,
    );
    let y = 312.0;
    let third = (wfull - 16.0) / 3.0;
    knob_group(
        add,
        x0,
        y,
        third,
        "MIX",
        &[
            (ch(c, C_LEVEL), "Level"),
            (ch(c, C_PAN), "Pan"),
            (ch(c, C_SEND_A), "Delay"),
            (ch(c, C_SEND_B), "Reverb"),
        ],
        36.0,
        page,
    );
    knob_group(
        add,
        x0 + third + 8.0,
        y,
        third,
        "KEYS",
        &[
            (ch(c, C_KEY_LO), "Key Low"),
            (ch(c, C_KEY_HI), "Key High"),
            (ch(c, C_VELOCITY), "Velocity"),
            (ch(c, C_WHEEL), "Wheel"),
        ],
        36.0,
        page,
    );
    knob_group(
        add,
        x0 + 2.0 * (third + 8.0),
        y,
        third,
        "FX",
        &[
            (cx(c, CX_FX), "Effect"),
            (cx(c, CX_AMOUNT), "Amount"),
            (cx(c, CX_COLOR), "Color"),
            (cx(c, CX_FX_MIX), "Mix"),
        ],
        36.0,
        page,
    );
    let y = 424.0;
    add(
        Widget::Group {
            rect: R::new(x0, y, wfull, 128.0),
            label: "PLAY",
        },
        page,
    );
    add(
        Widget::Switch {
            param: ch(c, C_PLAY),
            rect: R::new(x0 + 16.0, y + 34.0, 260.0, 24.0),
            label: "Play mode",
        },
        page,
    );
    add(
        Widget::Switch {
            param: ch(c, C_OUT),
            rect: R::new(x0 + 300.0, y + 34.0, 260.0, 24.0),
            label: "Output",
        },
        page,
    );
    add(
        Widget::Toggle {
            param: ch(c, C_MUTE),
            rect: R::new(x0 + 590.0, y + 34.0, 90.0, 24.0),
            label: "Mute",
        },
        page,
    );
    add(
        Widget::Toggle {
            param: ch(c, C_SOLO),
            rect: R::new(x0 + 696.0, y + 34.0, 90.0, 24.0),
            label: "Solo",
        },
        page,
    );
    add(
        Widget::Display {
            rect: R::new(x0 + 16.0, y + 72.0, wfull - 32.0, 46.0),
            id: ui::CH_INFO + c as u32,
        },
        page,
    );
}

fn master_page(add: Add) {
    let page = PAGE_MASTER;
    let x0 = CHEEK_W + 10.0;
    let wfull = WIDTH_PX - 2.0 * x0;
    let half = wfull * 0.5 - 4.0;
    let x1 = x0 + wfull * 0.5 + 4.0;
    knob_group(
        add,
        x0,
        100.0,
        half,
        "DELAY (SEND A)",
        &[
            (DELAY_TIME, "Time"),
            (DELAY_FB, "Feedback"),
            (DELAY_TONE, "Tone"),
            (DELAY_RETURN, "Return"),
        ],
        40.0,
        page,
    );
    knob_group(
        add,
        x1,
        100.0,
        half,
        "REVERB (SEND B)",
        &[
            (REVERB_SIZE, "Size"),
            (REVERB_DECAY, "Decay"),
            (REVERB_TONE, "Tone"),
            (REVERB_RETURN, "Return"),
        ],
        40.0,
        page,
    );
    knob_group(
        add,
        x0,
        212.0,
        half,
        "MOVEMENT",
        &[
            (SWEEP, "Sweep"),
            (SWEEP_RATE, "Rate"),
            (SWEEP_CENTER, "Center"),
            (TREM, "Tremolo"),
            (TREM_RATE, "Rate"),
            (BREATH, "Breath"),
            (BREATH_RATE, "Rate"),
        ],
        34.0,
        page,
    );
    knob_group(
        add,
        x1,
        212.0,
        half,
        "TAPE",
        &[
            (TAPE, "Saturate"),
            (WOW, "Wow"),
            (FLUTTER, "Flutter"),
            (HISS, "Hiss"),
        ],
        40.0,
        page,
    );
    knob_group(
        add,
        x0,
        324.0,
        half,
        "COLOUR AND OUTPUT",
        &[
            (MOD, "Mod"),
            (DIST, "Distort"),
            (WIDTH, "Width"),
            (SEED, "Seed"),
            (DARKNESS, "Darkness"),
            (MASTER, "Master"),
        ],
        36.0,
        page,
    );
    knob_group(
        add,
        x1,
        324.0,
        half,
        "SPACE",
        &[
            (SPACE, "Room"),
            (SPACE_MIX, "Room Mix"),
            (DISTANCE, "Distance"),
            (SHIMMER, "Shimmer"),
        ],
        40.0,
        page,
    );
    add(
        Widget::Group {
            rect: R::new(x0, 436.0, wfull, 116.0),
            label: "MODES",
        },
        page,
    );
    add(
        Widget::Switch {
            param: DELAY_MODE,
            rect: R::new(x0 + 16.0, 470.0, 250.0, 24.0),
            label: "Delay mode",
        },
        page,
    );
    add(
        Widget::Switch {
            param: MOD_MODE,
            rect: R::new(x0 + 282.0, 470.0, 170.0, 24.0),
            label: "Mod mode",
        },
        page,
    );
    add(
        Widget::Toggle {
            param: LIMITER,
            rect: R::new(x0 + 468.0, 470.0, 100.0, 24.0),
            label: "Limiter",
        },
        page,
    );
    add(
        Widget::Switch {
            param: FREEZE,
            rect: R::new(x0 + 584.0, 470.0, wfull - 600.0, 24.0),
            label: "Freeze",
        },
        page,
    );
    add(
        Widget::Display {
            rect: R::new(x0 + 16.0, 506.0, wfull * 0.5 - 24.0, 40.0),
            id: ui::MASTER_INFO,
        },
        page,
    );
    add(
        Widget::File {
            slot: STR_IR,
            rect: R::new(x0 + wfull * 0.5, 512.0, wfull * 0.5 - 16.0, 26.0),
            label: "Room IR",
            exts: &["wav"],
            library: "ir",
            link: None,
        },
        page,
    );
}

fn input_page(add: Add) {
    let page = PAGE_INPUT;
    let x0 = CHEEK_W + 10.0;
    let wfull = WIDTH_PX - 2.0 * x0;
    let half = wfull * 0.5 - 4.0;
    let x1 = x0 + wfull * 0.5 + 4.0;
    knob_group(
        add,
        x0,
        100.0,
        half,
        "INPUT",
        &[(IN_GAIN, "Gain"), (IN_GATE, "Gate")],
        44.0,
        page,
    );
    add(
        Widget::Group {
            rect: R::new(x0, 212.0, half, 120.0),
            label: "LEVEL",
        },
        page,
    );
    add(
        Widget::Display {
            rect: R::new(x0 + 10.0, 236.0, half - 20.0, 88.0),
            id: ui2::IN_INFO,
        },
        page,
    );
    add(
        Widget::Group {
            rect: R::new(x1, 100.0, half, 232.0),
            label: "RESAMPLE",
        },
        page,
    );
    add(
        Widget::Switch {
            param: RS_SOURCE,
            rect: R::new(x1 + 12.0, 134.0, half - 24.0, 24.0),
            label: "Record from",
        },
        page,
    );
    add(
        Widget::Switch {
            param: RS_DEST,
            rect: R::new(x1 + 12.0, 184.0, half - 24.0, 24.0),
            label: "Into channel",
        },
        page,
    );
    add(
        Widget::Switch {
            param: RS_BARS,
            rect: R::new(x1 + 12.0, 234.0, half - 24.0, 24.0),
            label: "Length",
        },
        page,
    );
    add(
        Widget::Display {
            rect: R::new(x1 + 12.0, 268.0, half - 24.0, 56.0),
            id: ui2::RS_INFO,
        },
        page,
    );
}

fn pulse_page(add: Add) {
    let page = PAGE_PULSE;
    let x0 = CHEEK_W + 10.0;
    let wfull = WIDTH_PX - 2.0 * x0;
    add(
        Widget::Display {
            rect: R::new(x0, 96.0, wfull, 326.0),
            id: ui_pulse::PULSE,
        },
        page,
    );
    let half = wfull * 0.45 - 4.0;
    knob_group(
        add,
        x0,
        430.0,
        half,
        "RHYTHM",
        &[
            (P_LEVEL, "Level"),
            (P_SWING, "Swing"),
            (P_HUMAN, "Humanize"),
            (P_SEND_A, "Delay"),
            (P_SEND_B, "Reverb"),
        ],
        38.0,
        page,
    );
    let x1 = x0 + half + 8.0;
    let w1 = wfull - half - 8.0;
    add(
        Widget::Group {
            rect: R::new(x1, 430.0, w1, 104.0),
            label: "LIVE",
        },
        page,
    );
    // Variation and Auto fill stacked on the left, Notes on the right.
    let cw = (w1 - 36.0) / 2.0;
    for (p, l, x, y) in [
        (P_VAR, "Variation", x1 + 12.0, 462.0),
        (P_FILL, "Auto fill", x1 + 12.0, 504.0),
        (P_NOTES, "Notes", x1 + 24.0 + cw, 462.0),
        (P_OUT, "Output", x1 + 24.0 + cw, 504.0),
    ] {
        add(
            Widget::Switch {
                param: p,
                rect: R::new(x, y, cw, 22.0),
                label: l,
            },
            page,
        );
    }
}

fn pulse_fx_page(add: Add) {
    let page = PAGE_PULSE_FX;
    let x0 = CHEEK_W + 10.0;
    let wfull = WIDTH_PX - 2.0 * x0;
    let half = wfull * 0.5 - 4.0;
    let x1 = x0 + wfull * 0.5 + 4.0;
    // The drum bus: four knobs and the saturation type at the right.
    add(
        Widget::Group {
            rect: R::new(x0, 100.0, half, 104.0),
            label: "DRUM BUS",
        },
        page,
    );
    let kw = half - 120.0;
    for (i, (p, l)) in [
        (P_SAT, "Saturate"),
        (P_PUMP, "Pump"),
        (P_SOFTEN, "Soften"),
        (P_ROOM, "Room"),
    ]
    .iter()
    .enumerate()
    {
        knob(
            add,
            *p,
            x0 + kw / 4.0 * (i as f32 + 0.5),
            154.0,
            40.0,
            l,
            page,
        );
    }
    add(
        Widget::Switch {
            param: P_SAT_KIND,
            rect: R::new(x0 + kw + 6.0, 146.0, 104.0, 22.0),
            label: "Saturation",
        },
        page,
    );
    // Cassette and crush on the left, the old sampler on the right.
    knob_group(
        add,
        x1,
        100.0,
        half * 0.5 - 4.0,
        "CASSETTE AND CRUSH",
        &[(P_WEAR, "Tape Wear"), (P_CRUSH, "Crush")],
        40.0,
        page,
    );
    let xs = x1 + half * 0.5 + 4.0;
    let ws = half * 0.5 - 4.0;
    add(
        Widget::Group {
            rect: R::new(xs, 100.0, ws, 104.0),
            label: "OLD SAMPLER",
        },
        page,
    );
    for (p, l, y) in [(P_BITS, "Bits", 132.0), (P_RATE, "Rate", 176.0)] {
        add(
            Widget::Switch {
                param: p,
                rect: R::new(xs + 10.0, y, ws - 20.0, 20.0),
                label: l,
            },
            page,
        );
    }
    knob_group(
        add,
        x0,
        212.0,
        half,
        "FILTER",
        &[
            (P_CUTOFF, "Cutoff"),
            (P_RESO, "Resonance"),
            (P_SWEEP, "Sweep"),
            (P_SWEEP_RATE, "Sweep Rate"),
        ],
        40.0,
        page,
    );
    knob_group(
        add,
        x1,
        212.0,
        half,
        "FX SLOT (EACH VOICE'S FX SEND)",
        &[
            (P_FX_AMOUNT, "Amount"),
            (P_FX_COLOR, "Color"),
            (P_FX_MIX, "Mix"),
        ],
        40.0,
        page,
    );
    add(
        Widget::Group {
            rect: R::new(x0, 324.0, wfull, 70.0),
            label: "EFFECT",
        },
        page,
    );
    add(
        Widget::Switch {
            param: P_FX,
            rect: R::new(x0 + 12.0, 356.0, wfull - 24.0, 26.0),
            label: "",
        },
        page,
    );
    knob_group(
        add,
        x0,
        402.0,
        wfull,
        "SENDS",
        &[
            (P_SEND_A, "Delay Send"),
            (P_SEND_B, "Reverb Send"),
            (P_LEVEL, "PULSE Level"),
        ],
        40.0,
        page,
    );
}

fn scenes_page(add: Add) {
    let page = PAGE_SCENES;
    let x0 = CHEEK_W + 10.0;
    let wfull = WIDTH_PX - 2.0 * x0;
    add(
        Widget::Display {
            rect: R::new(x0, 100.0, 560.0, 452.0),
            id: ui::SCENES,
        },
        page,
    );
    let xr = x0 + 572.0;
    let wr = wfull - 572.0;
    add(
        Widget::Group {
            rect: R::new(xr, 100.0, wr, 120.0),
            label: "PERFORM",
        },
        page,
    );
    knob(add, PATCH, xr + wr * 0.17, 156.0, 40.0, "Patch", page);
    knob(add, SCENE, xr + wr * 0.5, 156.0, 40.0, "Scene", page);
    knob(add, MORPH, xr + wr * 0.83, 156.0, 40.0, "Morph", page);
    add(
        Widget::Group {
            rect: R::new(xr, 228.0, wr, 324.0),
            label: "MIDI",
        },
        page,
    );
    add(
        Widget::Switch {
            param: KS_ZONE,
            rect: R::new(xr + 12.0, 262.0, wr - 24.0, 24.0),
            label: "Keyswitch zone",
        },
        page,
    );
    add(
        Widget::Switch {
            param: PC_MODE,
            rect: R::new(xr + 12.0, 312.0, wr - 24.0, 24.0),
            label: "Program change",
        },
        page,
    );
    knob(add, MIDI_CH, xr + wr * 0.25, 392.0, 40.0, "MIDI Ch", page);
    knob(add, TEMPO, xr + wr * 0.75, 392.0, 40.0, "Tempo", page);
    add(
        Widget::Display {
            rect: R::new(xr + 12.0, 448.0, wr - 24.0, 96.0),
            id: ui::LEARN,
        },
        page,
    );
}

/// RITUAL and KEY: the arc on the left, RITUAL's controls on the right,
/// KEY below.
fn ritual_page(add: Add) {
    let page = PAGE_RITUAL;
    let x0 = CHEEK_W + 10.0;
    let wfull = WIDTH_PX - 2.0 * x0;
    add(
        Widget::Display {
            rect: R::new(x0, 100.0, 560.0, 300.0),
            id: ui_ritual::RITUAL,
        },
        page,
    );
    let xr = x0 + 572.0;
    let wr = wfull - 572.0;
    add(
        Widget::Group {
            rect: R::new(xr, 100.0, wr, 300.0),
            label: "RITUAL",
        },
        page,
    );
    add(
        Widget::Toggle {
            param: R_ON,
            rect: R::new(xr + 12.0, 126.0, wr - 24.0, 30.0),
            label: "Ritual",
        },
        page,
    );
    add(
        Widget::Switch {
            param: R_ARC,
            rect: R::new(xr + 12.0, 178.0, wr - 24.0, 22.0),
            label: "Arc",
        },
        page,
    );
    for (i, (p, l)) in [
        (R_LENGTH, "Length"),
        (R_ACTIVITY, "Activity"),
        (R_SEED, "Seed"),
        (R_SINK, "Sink"),
    ]
    .iter()
    .enumerate()
    {
        knob(
            add,
            *p,
            xr + wr / 4.0 * (i as f32 + 0.5),
            240.0,
            28.0,
            l,
            page,
        );
    }
    let half = (wr - 36.0) / 2.0;
    add(
        Widget::Switch {
            param: R_PLAY,
            rect: R::new(xr + 12.0, 318.0, half, 22.0),
            label: "Ritual plays",
        },
        page,
    );
    add(
        Widget::Switch {
            param: R_END,
            rect: R::new(xr + 24.0 + half, 318.0, half, 22.0),
            label: "At the end",
        },
        page,
    );
    add(
        Widget::Switch {
            param: R_SINK_ARCS,
            rect: R::new(xr + 12.0, 366.0, wr - 24.0, 22.0),
            label: "Sink on",
        },
        page,
    );
    add(
        Widget::Group {
            rect: R::new(x0, 408.0, 566.0, 144.0),
            label: "KEY",
        },
        page,
    );
    add(
        Widget::Switch {
            param: K_ON,
            rect: R::new(x0 + 12.0, 440.0, 196.0, 22.0),
            label: "Key",
        },
        page,
    );
    knob(add, K_ROOT, x0 + 40.0, 506.0, 28.0, "Root", page);
    knob(add, K_MODE, x0 + 104.0, 506.0, 28.0, "Mode", page);
    knob(add, K_CHORD, x0 + 168.0, 506.0, 28.0, "Chord", page);
    knob(add, K_DRIFT, x0 + 232.0, 506.0, 28.0, "Drift", page);
    add(
        Widget::Display {
            rect: R::new(x0 + 270.0, 424.0, 288.0, 120.0),
            id: ui_ritual::KEY_INFO,
        },
        page,
    );
    // REGISTER (0.23): the patch's own register or the app's.
    let xg = x0 + 572.0;
    let wg = wfull - 572.0;
    add(
        Widget::Group {
            rect: R::new(xg, 408.0, wg, 144.0),
            label: "REGISTER",
        },
        page,
    );
    add(
        Widget::Toggle {
            param: REG_OWN,
            rect: R::new(xg + 12.0, 430.0, 92.0, 24.0),
            label: "Own",
        },
        page,
    );
    add(
        Widget::Switch {
            param: REG_UNIT,
            rect: R::new(xg + 112.0, 432.0, wg - 124.0, 20.0),
            label: "Unit",
        },
        page,
    );
    for (i, (p, l)) in [
        (REG_AMOUNT, "Register"),
        (REG_CEIL, "Ceiling"),
        (REG_FLOOR, "Floor"),
        (REG_DESC, "Descent"),
    ]
    .iter()
    .enumerate()
    {
        knob(
            add,
            *p,
            xg + wg / 4.0 * (i as f32 + 0.5),
            506.0,
            24.0,
            l,
            page,
        );
    }
}

/// KIT (0.23): the PULSE kit's pads (`ui_kit`).
/// KIT (0.23): PULSE's pads, their names, samples and edits, and the kit
/// tools (`ui_kit`).
fn kit_page(add: Add) {
    let x0 = CHEEK_W + 10.0;
    add(
        Widget::Display {
            rect: R::new(x0, 96.0, WIDTH_PX - 2.0 * x0, 456.0),
            id: ui_kit::KIT,
        },
        PAGE_KIT,
    );
}

/// LOOPS: a row per looper, its display (state, where it is, the
/// buttons) and its settings.
fn loops_page(add: Add) {
    let page = PAGE_LOOPS;
    let x0 = CHEEK_W + 10.0;
    let wfull = WIDTH_PX - 2.0 * x0;
    let rh = 75.0;
    for c in 0..CHANNELS {
        let y = 98.0 + c as f32 * rh;
        add(
            Widget::Display {
                rect: R::new(x0, y + 4.0, 400.0, rh - 10.0),
                id: ui_memory::LOOP_ROW + c as u32,
            },
            page,
        );
        let ky = y + 28.0;
        knob(add, lp(c, LP_BARS), x0 + 440.0, ky, 20.0, "Bars", page);
        knob(add, lp(c, LP_DECAY), x0 + 504.0, ky, 20.0, "Decay", page);
        knob(add, lp(c, LP_CHAR), x0 + 568.0, ky, 20.0, "Wear", page);
        knob(add, lp(c, LP_LEVEL), x0 + 632.0, ky, 20.0, "Level", page);
        add(
            Widget::Switch {
                param: lp(c, LP_SOURCE),
                rect: R::new(x0 + 680.0, y + 22.0, 170.0, 20.0),
                label: "Records",
            },
            page,
        );
        add(
            Widget::Toggle {
                param: lp(c, LP_HOLD),
                rect: R::new(x0 + 860.0, y + 18.0, wfull - 860.0, 26.0),
                label: "Hold",
            },
            page,
        );
    }
}

/// DESCENT: the macro, its mapping and the gestures.
fn descent_page(add: Add) {
    let page = PAGE_DESCENT;
    let x0 = CHEEK_W + 10.0;
    let wfull = WIDTH_PX - 2.0 * x0;
    add(
        Widget::Group {
            rect: R::new(x0, 100.0, 220.0, 250.0),
            label: "DESCENT",
        },
        page,
    );
    knob(add, DESCENT, x0 + 110.0, 210.0, 62.0, "Descent", page);
    add(
        Widget::Display {
            rect: R::new(x0 + 232.0, 100.0, wfull - 232.0, 250.0),
            id: ui_memory::DESC_INFO,
        },
        page,
    );
    add(
        Widget::Group {
            rect: R::new(x0, 360.0, wfull, 192.0),
            label: "GESTURES",
        },
        page,
    );
    add(
        Widget::Display {
            rect: R::new(x0 + 8.0, 380.0, wfull - 16.0, 166.0),
            id: ui_memory::GESTURES,
        },
        page,
    );
}

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let app = STANDALONE.load(Ordering::Acquire);
    let mut w: Vec<Widget> = Vec::new();
    let mut pages: Vec<u8> = Vec::new();
    {
        let mut add = |wd: Widget, page: u8| {
            w.push(wd);
            pages.push(page);
        };
        add(
            Widget::Display {
                rect: R::new(0.0, BODY.y, CHEEK_W, BODY.h),
                id: ui::CHEEK_L,
            },
            ALL_PAGES,
        );
        add(
            Widget::Display {
                rect: R::new(WIDTH_PX - CHEEK_W, BODY.y, CHEEK_W, BODY.h),
                id: ui::CHEEK_R,
            },
            ALL_PAGES,
        );
        add(
            Widget::Display {
                rect: R::new(CHEEK_W, BODY.y, WIDTH_PX - 2.0 * CHEEK_W, BODY.h),
                id: ui::MIX,
            },
            PAGE_MIX,
        );
        for c in 0..CHANNELS {
            channel_page(&mut add, c);
        }
        master_page(&mut add);
        scenes_page(&mut add);
        input_page(&mut add);
        add(
            Widget::Display {
                rect: R::new(CHEEK_W, BODY.y, WIDTH_PX - 2.0 * CHEEK_W, BODY.h),
                id: ui2::ROUTING,
            },
            PAGE_MIDI,
        );
        pulse_page(&mut add);
        pulse_fx_page(&mut add);
        kit_page(&mut add);
        ritual_page(&mut add);
        loops_page(&mut add);
        descent_page(&mut add);
        if app {
            add(
                Widget::Display {
                    rect: R::new(CHEEK_W, BODY.y, WIDTH_PX - 2.0 * CHEEK_W, BODY.h),
                    id: ui::LIVE,
                },
                PAGE_LIVE,
            );
            add(
                Widget::Display {
                    rect: R::new(CHEEK_W, BODY.y, WIDTH_PX - 2.0 * CHEEK_W, BODY.h),
                    id: ui::SETUP,
                },
                PAGE_SETUP,
            );
        }
    }
    // The F1 sheet over the whole body, shown only while open.
    w.push(Widget::Display {
        rect: BODY,
        id: ui2::HELP,
    });
    pages.push(niruaudio::gui::editor::MODAL_PAGE);
    EditorSpec {
        width: WIDTH_PX,
        height: HEIGHT_PX,
        tagline: "DARK AMBIENT SCENE CONSOLE",
        modal: Some(ui2::modal),
        key_up: Some(ui::key_up),
        widgets: w,
        pages: if app { PAGES_APP } else { PAGES_PLUGIN },
        page_tabs: TABS,
        page_slot: SCOPE_PAGE,
        // The app's title shows " *" while the patch is not saved.
        title_modified: app,
        widget_page: pages,
        ..Default::default()
    }
}

pub struct NiruDamb {
    pub damb: Damb,
    pub shared: Arc<Shared>,
    hand: Arc<Handoff>,
    loader: Option<std::thread::JoinHandle<()>>,
}

impl Drop for NiruDamb {
    fn drop(&mut self) {
        self.hand.stop.store(true, Ordering::Release);
        if let Some(t) = self.loader.take() {
            let _ = t.join();
        }
        live::forget(&self.shared);
    }
}

impl NiruDamb {
    /// The loader thread's hand-off (for tests and the app).
    pub fn handoff(&self) -> &Arc<Handoff> {
        &self.hand
    }
}

/// The eight hardware knobs (CC 70 to 77, `niruaudio::hw`): the six
/// channels' levels, Darkness and the master. A controller learned in
/// NIRUDAMB's own MIDI learn or as a trigger keeps its own job.
pub static HW_KNOBS: [HwKnob; 8] = [
    hw::knob(ch(0, C_LEVEL), "Ch 1"),
    hw::knob(ch(1, C_LEVEL), "Ch 2"),
    hw::knob(ch(2, C_LEVEL), "Ch 3"),
    hw::knob(ch(3, C_LEVEL), "Ch 4"),
    hw::knob(ch(4, C_LEVEL), "Ch 5"),
    hw::knob(ch(5, C_LEVEL), "Ch 6"),
    hw::knob(DARKNESS, "Darkness"),
    hw::knob(MASTER, "Master"),
];

impl Plugin for NiruDamb {
    fn hw_knobs() -> &'static [HwKnob] {
        &HW_KNOBS
    }
    fn hw_knob_taken(shared: &Shared, cc: u8) -> bool {
        damb::learn_owns(shared, cc)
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
    fn aux_outputs() -> &'static [&'static str] {
        &["Ch 1", "Ch 2", "Ch 3", "Ch 4", "Ch 5", "Ch 6", "PULSE"]
    }
    fn data_len() -> usize {
        DATA_LEN
    }
    fn strings() -> &'static [&'static str] {
        &live::STRING_KEYS
    }
    fn preset_strings() -> &'static [usize] {
        &[
            0,
            1,
            2,
            3,
            4,
            5,
            STR_IR,
            STR_PULSE,
            STR_PULSE + 1,
            STR_PULSE + 2,
            STR_PULSE + 3,
            STR_PULSE + 4,
            STR_PULSE + 5,
            STR_PULSE + 6,
            STR_PULSE + 7,
        ]
    }
    fn instrument_input() -> bool {
        // The Input source and Resample: the track's audio, with no
        // latency (REAPER feeds an instrument's input like an effect's).
        true
    }
    /// 0.23: the preview hears every format a pad loads.
    fn decode_preview(path: &std::path::Path) -> Option<(Vec<Vec<f32>>, u32)> {
        audiofile::decode(path).ok()
    }
    fn scope_len() -> usize {
        SCOPE_LEN
    }
    fn note_names() -> &'static [(u8, &'static str)] {
        &ui::NOTE_NAMES
    }
    fn new(sr: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let sr = sr.max(8000.0);
        let hand = Arc::new(Handoff::new());
        live::register(&shared, &hand);
        let mut damb = Damb::new(sr, shared.clone(), hand.clone());
        // The factory bank at once, so program changes work before the
        // loader has looked at anything.
        damb.bank = Some(Arc::new(live::factory_bank(FACTORY)));
        hand.served.store(true, Ordering::Release);
        let loader = {
            let (s, h) = (shared.clone(), hand.clone());
            std::thread::Builder::new()
                .name("nirudamb-loader".into())
                .spawn(move || live::run_loader(s, h, FACTORY))
                .ok()
        };
        if loader.is_none() {
            hand.served.store(false, Ordering::Release);
        }
        NiruDamb {
            damb,
            shared,
            hand,
            loader,
        }
    }
    fn reset(&mut self) {
        self.damb.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.damb
            .process(values, &ctx.transport, ctx.notes, l, r, &mut []);
    }
    fn process_aux(
        &mut self,
        values: &[f32],
        ctx: &Context,
        l: &mut [f32],
        r: &mut [f32],
        aux: &mut [AuxBus],
    ) {
        self.damb
            .process(values, &ctx.transport, ctx.notes, l, r, aux);
    }
    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        ui::draw(id, c, rect, shared, pal);
    }
    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        ui::draw_background(id, c, rect, pal);
    }
    fn display_look(id: u32, shared: &Shared) -> u64 {
        ui::look(id, shared)
    }
    fn draw_display_overlay(
        id: u32,
        c: &mut Canvas,
        rect: R,
        shared: &Shared,
        _pal: &Palette,
    ) -> Vec<R> {
        match id {
            ui_pulse::PULSE => ui_pulse::overlay(c, rect, shared),
            _ => Vec::new(),
        }
    }
    fn display_overlay_look(id: u32, shared: &Shared) -> u64 {
        match id {
            ui_pulse::PULSE => ui_pulse::overlay_look(shared),
            _ => 0,
        }
    }
    fn display_mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
        ui::mouse(id, ev, x, y, rect, shared)
    }
    fn display_key(ev: &niruaudio::gui::keys::KeyEvent, shared: &Shared) -> bool {
        ui::key(ev, shared)
    }
    fn display_help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        ui::help(id, x, y, rect, shared)
    }
    fn frame_rate(shared: &Shared) -> u32 {
        ui::frame_rate(shared)
    }
    fn tail_samples(&self) -> u32 {
        (self.damb.tail_s() * self.shared.sample_rate.get()).min(u32::MAX as f32 / 2.0) as u32
    }
    fn busy(&self) -> bool {
        // The hiss fading out, a tail ringing after a patch change, a
        // Resample waiting for its bar, an Input channel listening.
        !self.damb.idle() || self.damb.listening()
    }
}

niruaudio::export_plugin!(NiruDamb);
