//! NIRUSYNTH: A synthesizer for dark ambient, death industrial, pagan ambient and dark noir.
//!
//! Three oscillators per voice (analogue shapes and wavetables, all
//! band-limited, with unison, drift and FM), a sub oscillator and noise,
//! two filters (ladder, state variable, formant, comb), three envelopes,
//! three LFOs, an eight-slot modulation matrix, poly, mono, legato and drone
//! hold, and tape, chorus, delay and reverb at the end. CLAP and VST3.
pub mod arp;
pub mod display;
pub mod dsp;
pub mod fx;
pub mod params;
pub mod sweep;
pub mod synth;
pub mod tables;
#[cfg(test)]
mod tests;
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
    include_str!("../presets/02-cathedral-drone.toml"),
    include_str!("../presets/03-abyss-hum.toml"),
    include_str!("../presets/04-iron-rain-drone.toml"),
    include_str!("../presets/05-black-monolith.toml"),
    include_str!("../presets/06-ash-choir.toml"),
    include_str!("../presets/07-frozen-steppe.toml"),
    include_str!("../presets/08-noir-strings.toml"),
    include_str!("../presets/09-mourning-veil.toml"),
    include_str!("../presets/10-doom-sub.toml"),
    include_str!("../presets/11-industrial-grind-bass.toml"),
    include_str!("../presets/12-ritual-pulse.toml"),
    include_str!("../presets/13-crypt-bass.toml"),
    include_str!("../presets/14-noir-saxophone.toml"),
    include_str!("../presets/15-wailing-spirit.toml"),
    include_str!("../presets/16-rust-lead.toml"),
    include_str!("../presets/17-bone-flute.toml"),
    include_str!("../presets/18-horn-of-the-north.toml"),
    include_str!("../presets/19-shaman-drone.toml"),
    include_str!("../presets/20-throat-of-the-earth.toml"),
    include_str!("../presets/21-funeral-bells.toml"),
    include_str!("../presets/22-rusted-chimes.toml"),
    include_str!("../presets/23-tank-hits.toml"),
    include_str!("../presets/24-anvil-of-hel.toml"),
    include_str!("../presets/25-static-storm.toml"),
    include_str!("../presets/26-wind-of-the-wastes.toml"),
    include_str!("../presets/27-machine-breath.toml"),
    include_str!("../presets/28-dark-organ.toml"),
    include_str!("../presets/29-broken-music-box.toml"),
    include_str!("../presets/30-noir-piano-ghost.toml"),
    include_str!("../presets/31-pulse-of-the-void.toml"),
    include_str!("../presets/32-eclipse-pad.toml"),
    include_str!("../presets/33-throat-singer.toml"),
    include_str!("../presets/34-tagelharpa-night.toml"),
    include_str!("../presets/35-hurdy-drone.toml"),
    include_str!("../presets/36-birch-horn-call.toml"),
    include_str!("../presets/37-bronze-lur.toml"),
    include_str!("../presets/110-spirit-throat-drone.toml"),
    include_str!("../presets/111-bone-flute-lament.toml"),
    include_str!("../presets/112-jaw-harp.toml"),
    include_str!("../presets/113-frost-spirits.toml"),
    include_str!("../presets/114-ritual-fire.toml"),
    include_str!("../presets/115-shaman-circle-arp.toml"),
    include_str!("../presets/116-overtone-chant.toml"),
    include_str!("../presets/38-forge-bellows.toml"),
    include_str!("../presets/39-iron-choir.toml"),
    include_str!("../presets/40-rusted-wheel.toml"),
    include_str!("../presets/41-cold-wave-bass.toml"),
    include_str!("../presets/42-1984-chorus-lead.toml"),
    include_str!("../presets/43-gothic-strings.toml"),
    include_str!("../presets/44-velvet-mausoleum.toml"),
    include_str!("../presets/93-chorused-pick-bass.toml"),
    include_str!("../presets/94-mausoleum-string-machine.toml"),
    include_str!("../presets/95-obsidian-brass.toml"),
    include_str!("../presets/96-glass-tears-lead.toml"),
    include_str!("../presets/97-cold-bell-pluck.toml"),
    include_str!("../presets/98-post-punk-eighths.toml"),
    include_str!("../presets/99-black-lace-sequence.toml"),
    include_str!("../presets/100-syndrum-fall.toml"),
    include_str!("../presets/101-mourning-vox-pad.toml"),
    include_str!("../presets/150-deathrock-lead.toml"),
    include_str!("../presets/151-nave-of-shadows.toml"),
    include_str!("../presets/152-flanged-string-machine.toml"),
    include_str!("../presets/153-batcave-bass.toml"),
    include_str!("../presets/154-tolling-choir-bell.toml"),
    include_str!("../presets/155-gothic-harpsichord.toml"),
    include_str!("../presets/156-gothic-machine-stab.toml"),
    include_str!("../presets/45-neon-crypt-pad.toml"),
    include_str!("../presets/46-vhs-lead.toml"),
    include_str!("../presets/47-analog-dread.toml"),
    include_str!("../presets/48-neon-hearse-bass.toml"),
    include_str!("../presets/49-smoky-tines.toml"),
    include_str!("../presets/50-tape-choir-noir.toml"),
    include_str!("../presets/51-rain-window-pad.toml"),
    include_str!("../presets/52-late-night-muted-brass.toml"),
    include_str!("../presets/53-smoke-ring-bass.toml"),
    include_str!("../presets/84-smoked-vibraphone.toml"),
    include_str!("../presets/135-detective-piano.toml"),
    include_str!("../presets/136-midnight-celesta.toml"),
    include_str!("../presets/137-hazy-reed-piano.toml"),
    include_str!("../presets/138-smoke-room-organ.toml"),
    include_str!("../presets/157-gymnopedie-upright.toml"),
    include_str!("../presets/158-felt-piano-room.toml"),
    include_str!("../presets/159-worn-parlour-piano.toml"),
    include_str!("../presets/160-cafe-1926-piano.toml"),
    include_str!("../presets/161-dusty-celesta-piano.toml"),
    include_str!("../presets/162-cassette-piano.toml"),
    include_str!("../presets/163-distant-hall-piano.toml"),
    include_str!("../presets/54-ambient-1993-pad.toml"),
    include_str!("../presets/55-floating-glass.toml"),
    include_str!("../presets/56-dub-space-chord.toml"),
    include_str!("../presets/57-satellite-breath.toml"),
    include_str!("../presets/58-necropolis-wind.toml"),
    include_str!("../presets/59-black-ice-drone.toml"),
    include_str!("../presets/60-shortwave-requiem.toml"),
    include_str!("../presets/61-plenum-of-ashes.toml"),
    include_str!("../presets/85-void-bass.toml"),
    include_str!("../presets/86-dread-swell.toml"),
    include_str!("../presets/87-cavern-breath.toml"),
    include_str!("../presets/88-ossuary-drone.toml"),
    include_str!("../presets/89-glacial-halo.toml"),
    include_str!("../presets/90-ghost-signal-drift.toml"),
    include_str!("../presets/91-sepulchre-choir.toml"),
    include_str!("../presets/92-tidal-dread.toml"),
    include_str!("../presets/62-sirens-of-rust.toml"),
    include_str!("../presets/63-iron-lung-engine.toml"),
    include_str!("../presets/64-gallows-bow.toml"),
    include_str!("../presets/65-interference-grid.toml"),
    include_str!("../presets/102-noise-wall.toml"),
    include_str!("../presets/103-rivet-hammer.toml"),
    include_str!("../presets/104-furnace-sub.toml"),
    include_str!("../presets/105-feedback-howl.toml"),
    include_str!("../presets/106-piston-pulse.toml"),
    include_str!("../presets/107-bunker-hum.toml"),
    include_str!("../presets/108-chain-drag.toml"),
    include_str!("../presets/109-grinder-sequence.toml"),
    include_str!("../presets/66-cold-wave-arp.toml"),
    include_str!("../presets/67-neon-crypt-sequence.toml"),
    include_str!("../presets/68-ritual-pulse-arp.toml"),
    include_str!("../presets/69-glass-rain-arp.toml"),
    include_str!("../presets/70-funeral-march-sequence.toml"),
    include_str!("../presets/71-hearse-lights-arp.toml"),
    include_str!("../presets/72-catacomb-bells-sequence.toml"),
    include_str!("../presets/73-blood-moon-choir-arp.toml"),
    include_str!("../presets/74-iron-dance-sequence.toml"),
    include_str!("../presets/75-black-ice-cascade.toml"),
    include_str!("../presets/131-war-drum-ostinato.toml"),
    include_str!("../presets/132-banner-march.toml"),
    include_str!("../presets/133-legion-ostinato.toml"),
    include_str!("../presets/134-spirit-circle-arp.toml"),
    include_str!("../presets/76-monolith-fuzz-bass.toml"),
    include_str!("../presets/77-funeral-choir-swell.toml"),
    include_str!("../presets/78-lament-cello-lead.toml"),
    include_str!("../presets/121-sludge-chord-bass.toml"),
    include_str!("../presets/122-doom-wail-lead.toml"),
    include_str!("../presets/123-dirge-organ-bass.toml"),
    include_str!("../presets/124-tar-pit-drone.toml"),
    include_str!("../presets/125-funeral-doom-pad.toml"),
    include_str!("../presets/79-frame-drum.toml"),
    include_str!("../presets/80-iron-gong.toml"),
    include_str!("../presets/117-deep-skin-drum.toml"),
    include_str!("../presets/118-bone-rattle.toml"),
    include_str!("../presets/119-barrow-tom.toml"),
    include_str!("../presets/120-slit-log-drum.toml"),
    include_str!("../presets/81-rising-dread.toml"),
    include_str!("../presets/82-seance-radio.toml"),
    include_str!("../presets/83-catacomb-heartbeat.toml"),
    include_str!("../presets/126-haunted-nursery.toml"),
    include_str!("../presets/127-under-the-floorboards.toml"),
    include_str!("../presets/128-shrieking-strings.toml"),
    include_str!("../presets/129-possession-choir.toml"),
    include_str!("../presets/130-night-terror-pulse.toml"),
    include_str!("../presets/139-castle-hall-organ.toml"),
    include_str!("../presets/140-tower-choir.toml"),
    include_str!("../presets/141-wizard-s-flute.toml"),
    include_str!("../presets/142-forest-kingdom-strings.toml"),
    include_str!("../presets/143-crypt-harpsichord.toml"),
    include_str!("../presets/144-dungeon-bell-keys.toml"),
    include_str!("../presets/145-abyss-riser.toml"),
    include_str!("../presets/146-trailer-impact.toml"),
    include_str!("../presets/147-sub-drop.toml"),
    include_str!("../presets/148-reverse-swell.toml"),
    include_str!("../presets/149-dark-horizon-brass.toml"),
    include_str!("../presets/164-noir-sid-lead.toml"),
    include_str!("../presets/165-sid-pwm-pad.toml"),
    include_str!("../presets/166-ring-mod-sid-bells.toml"),
    include_str!("../presets/167-sid-minor-chord-arp.toml"),
    include_str!("../presets/168-sid-dark-bass.toml"),
    include_str!("../presets/169-sid-ambient-drone.toml"),
    include_str!("../presets/170-loader-screen-nocturne.toml"),
    include_str!("../presets/171-sync-tear-lead.toml"),
    include_str!("../presets/172-cold-tracker-echoes.toml"),
    include_str!("../presets/173-synced-ladder-sweep-pad.toml"),
    include_str!("../presets/174-gated-sixteenths-pad.toml"),
    include_str!("../presets/175-dotted-eighth-filter-pulse.toml"),
    include_str!("../presets/176-two-bar-ladder-swell.toml"),
    include_str!("../presets/177-triplet-wobble-bass.toml"),
    include_str!("../presets/178-sample-and-hold-filter-sequence.toml"),
    include_str!("../presets/179-berlin-step-filter-sequence.toml"),
    include_str!("../presets/180-ping-pong-sweep-drone.toml"),
    include_str!("../presets/181-notch-phaser-pad.toml"),
    include_str!("../presets/182-cold-wave-pulse.toml"),
    include_str!("../presets/183-industrial-noise-sweep.toml"),
    include_str!("../presets/184-ritual-breath-drone.toml"),
    include_str!("../presets/185-choir-quarter-pulse.toml"),
    include_str!("../presets/186-doom-half-note-grind.toml"),
    include_str!("../presets/187-smoke-room-notch-organ.toml"),
    include_str!("../presets/188-smooth-random-haze.toml"),
    include_str!("../presets/189-hurdy-gate-dance.toml"),
    include_str!("../presets/190-vowel-step-choir.toml"),
    include_str!("../presets/191-free-running-cello-swirl.toml"),
    include_str!("../presets/192-furnace-step-pulse.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUSYNTH",
    slug: "nirusynth",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "A synthesizer for dark ambient, death industrial, pagan ambient and dark noir",
    clap_id: "io.github.nirucon.nirusynth",
    clap_features: &["instrument", "synthesizer", "stereo"],
    vst3_cid: [
        0xd2, 0x91, 0x44, 0x63, 0x40, 0x56, 0x4a, 0x07, 0x8e, 0x8f, 0x80, 0x45, 0x4c, 0x8d, 0x6a,
        0x51,
    ],
    vst3_category: "Instrument|Synth",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirusynth",
    lv2_class: "lv2:InstrumentPlugin",
};

pub const WIDTH: f32 = 1120.0;
pub const HEIGHT: f32 = 748.0;
const KNOB: f32 = 28.0;

/// A group of knob rows: where each cell's centre is.
struct Grid {
    x: f32,
    y: f32,
    caption: f32,
    pitch: f32,
}

impl Grid {
    fn width(caption: f32, pitch: f32, cols: usize) -> f32 {
        16.0 + caption + pitch * cols as f32
    }
    fn cx(&self, c: usize) -> f32 {
        self.x + 8.0 + self.caption + self.pitch * (c as f32 + 0.5)
    }
    fn cy(&self, r: usize) -> f32 {
        self.y + 48.0 + 62.0 * r as f32
    }
}

/// Place groups side by side across the editor, spreading spare width
/// into the gaps. Returns each group's x.
fn row_of(widths: &[f32]) -> Vec<f32> {
    let margin = 10.0;
    let total: f32 = widths.iter().sum();
    let gap = ((WIDTH - 2.0 * margin - total) / (widths.len() - 1).max(1) as f32).max(4.0);
    let mut x = margin;
    widths
        .iter()
        .map(|w| {
            let at = x;
            x += w + gap;
            at
        })
        .collect()
}

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let mut w: Vec<Widget> = Vec::new();
    let knob = |w: &mut Vec<Widget>, param: usize, x: f32, y: f32, label: &'static str| {
        w.push(Widget::Knob {
            param,
            x,
            y,
            size: KNOB,
            label,
        })
    };
    let group = |w: &mut Vec<Widget>, x: f32, y: f32, width: f32, h: f32, label: &'static str| {
        w.push(Widget::Group {
            rect: R::new(x, y, width, h),
            label,
        })
    };
    let mut captions: Vec<Widget> = Vec::new();
    let caption = |c: &mut Vec<Widget>, g: &Grid, id: u32, rows: usize| {
        c.push(Widget::Display {
            rect: R::new(g.x + 10.0, g.cy(0) - 31.0, g.caption, 62.0 * rows as f32),
            id: display::CAPTION + id,
        })
    };

    // ---- band 1: oscillators and effects (two rows)
    let (y1, h1) = (56.0, 144.0);
    let op = 42.0;
    let fp = 42.0;
    let widths = [
        Grid::width(0.0, op, 5),
        Grid::width(0.0, op, 5),
        Grid::width(0.0, op, 5),
        Grid::width(0.0, fp, 2),
        Grid::width(0.0, fp, 2),
        Grid::width(0.0, fp, 2),
        Grid::width(0.0, fp, 2),
    ];
    let xs = row_of(&widths);
    let titles = ["OSC 1  /  FM", "OSC 2  /  SUB", "OSC 3  /  NOISE"];
    let extras = [
        [(FM_AMOUNT, "FM"), (FM_SOURCE, "FM Src")],
        [(SUB_LEVEL, "Sub"), (SUB_MODE, "Mode")],
        [(NOISE_LEVEL, "Noise"), (NOISE_COLOR, "Color")],
    ];
    for i in 0..3 {
        group(&mut w, xs[i], y1, widths[i], h1, titles[i]);
        let g = Grid {
            x: xs[i],
            y: y1,
            caption: 0.0,
            pitch: op,
        };
        let b = O1_WAVE + i * OSC_STRIDE;
        for (c, (p, l)) in [
            (b, "Wave"),
            (b + 1, "Shape"),
            (b + 2, "Octave"),
            (b + 3, "Semi"),
            (b + 4, "Fine"),
        ]
        .into_iter()
        .enumerate()
        {
            knob(&mut w, p, g.cx(c), g.cy(0), l);
        }
        let row2 = [
            (b + 5, "Level"),
            (b + 6, "Unison"),
            (b + 7, "Detune"),
            extras[i][0],
            extras[i][1],
        ];
        for (c, (p, l)) in row2.into_iter().enumerate() {
            knob(&mut w, p, g.cx(c), g.cy(1), l);
        }
    }
    let fx: [(&'static str, [(usize, &'static str); 4]); 4] = [
        (
            "TAPE",
            [
                (TAPE_DRIVE, "Drive"),
                (TAPE_AGE, "Age"),
                (TAPE_MIX, "Mix"),
                (TAPE_WOW, "Wow"),
            ],
        ),
        (
            "CHORUS",
            [
                (CHORUS_MODE, "Mode"),
                (CHORUS_RATE, "Rate"),
                (CHORUS_DEPTH, "Depth"),
                (CHORUS_MIX, "Mix"),
            ],
        ),
        (
            "DELAY",
            [
                (DELAY_TIME, "Time"),
                (DELAY_FEEDBACK, "Feedback"),
                (DELAY_MODE, "Mode"),
                (DELAY_MIX, "Mix"),
            ],
        ),
        (
            "REVERB",
            [
                (REVERB_SIZE, "Size"),
                (REVERB_DECAY, "Decay"),
                (REVERB_TONE, "Tone"),
                (REVERB_MIX, "Mix"),
            ],
        ),
    ];
    for (k, (title, cells)) in fx.into_iter().enumerate() {
        let gi = 3 + k;
        group(&mut w, xs[gi], y1, widths[gi], h1, title);
        let g = Grid {
            x: xs[gi],
            y: y1,
            caption: 0.0,
            pitch: fp,
        };
        for (c, (p, l)) in cells.into_iter().enumerate() {
            if p != usize::MAX {
                knob(&mut w, p, g.cx(c % 2), g.cy(c / 2), l);
            }
        }
    }

    // ---- band 2: filters, envelopes, LFOs, voice (three rows)
    let (y2, h2) = (204.0, 206.0);
    let p2 = 44.0;
    let widths = [
        Grid::width(46.0, p2, 6),
        Grid::width(40.0, p2, 5),
        Grid::width(34.0, p2, 6),
        Grid::width(0.0, p2, 3),
    ];
    let xs = row_of(&widths);
    // Filters.
    group(&mut w, xs[0], y2, widths[0], h2, "FILTERS");
    let g = Grid {
        x: xs[0],
        y: y2,
        caption: 46.0,
        pitch: p2,
    };
    caption(&mut captions, &g, 0, 3);
    for k in 0..2 {
        let b = F1_TYPE + k * FILTER_STRIDE;
        for (c, l) in ["Type", "Cutoff", "Reso", "Drive", "Key", "Env"]
            .into_iter()
            .enumerate()
        {
            knob(&mut w, b + c, g.cx(c), g.cy(k), l);
        }
    }
    w.push(Widget::Switch {
        param: FILTER_ROUTE,
        rect: R::new(g.cx(0) - 20.0, g.cy(2) - 6.0, p2 * 3.0, 22.0),
        label: "Routing",
    });
    knob(&mut w, VOWEL, g.cx(4), g.cy(2), "Vowel");
    // Envelopes.
    group(&mut w, xs[1], y2, widths[1], h2, "ENVELOPES");
    let g = Grid {
        x: xs[1],
        y: y2,
        caption: 40.0,
        pitch: p2,
    };
    caption(&mut captions, &g, 1, 3);
    for k in 0..3 {
        let b = AMP_ATTACK + k * ENV_STRIDE;
        for (c, l) in ["Attack", "Decay", "Sustain", "Release", "Curve"]
            .into_iter()
            .enumerate()
        {
            knob(&mut w, b + c, g.cx(c), g.cy(k), l);
        }
    }
    // LFOs.
    group(&mut w, xs[2], y2, widths[2], h2, "LFO");
    let g = Grid {
        x: xs[2],
        y: y2,
        caption: 34.0,
        pitch: p2,
    };
    caption(&mut captions, &g, 2, 3);
    for k in 0..3 {
        let b = LFO1_SHAPE + k * LFO_STRIDE;
        for (c, l) in ["Shape", "Rate", "Sync", "Phase", "Fade", "Mode"]
            .into_iter()
            .enumerate()
        {
            knob(&mut w, b + c, g.cx(c), g.cy(k), l);
        }
    }
    // Voice.
    group(&mut w, xs[3], y2, widths[3], h2, "VOICE");
    let g = Grid {
        x: xs[3],
        y: y2,
        caption: 0.0,
        pitch: p2,
    };
    knob(&mut w, VOICES, g.cx(0), g.cy(0), "Voices");
    knob(&mut w, VOICE_MODE, g.cx(1), g.cy(0), "Mode");
    knob(&mut w, GLIDE, g.cx(2), g.cy(0), "Glide");
    knob(&mut w, BEND_RANGE, g.cx(0), g.cy(1), "Bend");
    knob(&mut w, VELOCITY, g.cx(1), g.cy(1), "Velo");
    w.push(Widget::Toggle {
        param: HOLD,
        rect: R::new(g.cx(2) - 21.0, g.cy(1) - 11.0, 42.0, 22.0),
        label: "Hold",
    });
    knob(&mut w, DRIFT, g.cx(0), g.cy(2), "Drift");
    knob(&mut w, SPREAD, g.cx(1), g.cy(2), "Spread");

    // ---- band 3: modulation matrix, display, sweep, output
    let (y3, h3) = (414.0, 206.0);
    let pm = 41.0;
    let mw = Grid::width(46.0, pm, 8);
    let sp = 42.0;
    let sw = Grid::width(0.0, sp, 5);
    let ow = 90.0;
    let xs = row_of(&[mw, WIDTH - 20.0 - mw - sw - ow - 24.0, sw, ow]);
    group(&mut w, xs[0], y3, mw, h3, "MOD MATRIX");
    let g = Grid {
        x: xs[0],
        y: y3,
        caption: 46.0,
        pitch: pm,
    };
    caption(&mut captions, &g, 3, 3);
    const SLOT_NAMES: [&str; 8] = ["1", "2", "3", "4", "5", "6", "7", "8"];
    for (s, name) in SLOT_NAMES.into_iter().enumerate() {
        let b = M1_SRC + s * MOD_STRIDE;
        knob(&mut w, b, g.cx(s), g.cy(0), name);
        knob(&mut w, b + 1, g.cx(s), g.cy(1), "");
        knob(&mut w, b + 2, g.cx(s), g.cy(2), "");
    }
    let dx = xs[1];
    let dw = xs[2] - 8.0 - dx;
    // The sweep filter: what and how it moves, the range and the tone, the
    // timing.
    group(&mut w, xs[2], y3, sw, h3, "SWEEP");
    let g = Grid {
        x: xs[2],
        y: y3,
        caption: 0.0,
        pitch: sp,
    };
    w.push(Widget::Toggle {
        param: SW_ON,
        rect: R::new(g.cx(0) - 19.0, g.cy(0) - 11.0, 38.0, 22.0),
        label: "On",
    });
    let rows: [&[(usize, &'static str)]; 3] = [
        &[
            (SW_TYPE, "Type"),
            (SW_SHAPE, "Shape"),
            (SW_RATE, "Rate"),
            (SW_HZ, "Free"),
        ],
        &[
            (SW_LOW, "Low"),
            (SW_HIGH, "High"),
            (SW_RESO, "Reso"),
            (SW_DRIVE, "Drive"),
            (SW_MIX, "Mix"),
        ],
        &[
            (SW_TRIGGER, "Trigger"),
            (SW_PHASE, "Phase"),
            (SW_STEREO, "Stereo"),
            (SW_SMOOTH, "Smooth"),
        ],
    ];
    for (r, cells) in rows.into_iter().enumerate() {
        let first = if r == 0 { 1 } else { 0 };
        for (c, (p, l)) in cells.iter().enumerate() {
            knob(&mut w, *p, g.cx(c + first), g.cy(r), l);
        }
    }
    w.push(Widget::Display {
        rect: R::new(dx, y3, dw, 150.0),
        id: display::MAIN,
    });
    w.push(Widget::Display {
        rect: R::new(dx, y3 + 156.0, dw, h3 - 156.0),
        id: display::KEYS,
    });
    group(&mut w, xs[3], y3, ow, h3, "OUTPUT");
    let cx = xs[3] + ow * 0.5;
    w.push(Widget::Knob {
        param: OUTPUT,
        x: cx,
        y: y3 + 62.0,
        size: 44.0,
        label: "Level",
    });
    w.push(Widget::Toggle {
        param: LIMITER,
        rect: R::new(cx - 35.0, y3 + 118.0, 70.0, 22.0),
        label: "Limiter",
    });
    w.push(Widget::Reduction {
        rect: R::new(cx - 30.0, y3 + 160.0, 64.0, 9.0),
    });

    // ---- band 4: arpeggiator and step sequencer
    let (y4, h4) = (624.0, 104.0);
    let aw = Grid::width(0.0, p2, 6) + 62.0;
    let ax = 10.0;
    group(&mut w, ax, y4, aw, h4, "ARPEGGIATOR");
    let g = Grid {
        x: ax,
        y: y4,
        caption: 0.0,
        pitch: p2,
    };
    for (c, (p, l)) in [
        (ARP_MODE, "Mode"),
        (ARP_RATE, "Rate"),
        (ARP_OCT, "Octaves"),
        (ARP_GATE, "Gate"),
        (ARP_SWING, "Swing"),
        (ARP_STEPS, "Steps"),
    ]
    .into_iter()
    .enumerate()
    {
        knob(&mut w, p, g.cx(c), g.cy(0) + 4.0, l);
    }
    let tx = g.cx(5) + p2 * 0.5 + 6.0;
    w.push(Widget::Toggle {
        param: ARP_LATCH,
        rect: R::new(tx, y4 + 30.0, 48.0, 22.0),
        label: "Latch",
    });
    w.push(Widget::Toggle {
        param: ARP_SEQ,
        rect: R::new(tx, y4 + 64.0, 48.0, 22.0),
        label: "Seq",
    });
    let sx = ax + aw + 8.0;
    w.push(Widget::Display {
        rect: R::new(sx, y4, WIDTH - 10.0 - sx, h4),
        id: display::SEQ,
    });
    w.extend(captions);
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "DARK SYNTHESIZER",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruSynth {
    synth: synth::Synth,
    shared: Arc<Shared>,
}

impl NiruSynth {
    pub fn engine(&mut self) -> &mut synth::Synth {
        &mut self.synth
    }
}

impl Plugin for NiruSynth {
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
        NiruSynth {
            synth: synth::Synth::new(sr),
            shared,
        }
    }
    fn reset(&mut self) {
        self.synth.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        for (i, w) in self.synth.pattern.iter_mut().enumerate() {
            *w = self.shared.data_get(i);
        }
        self.synth
            .process(values, &ctx.transport, ctx.block_offset, ctx.notes, l, r);
        display::publish(&self.synth, &self.shared);
    }
    fn data_len() -> usize {
        arp::STEPS
    }
    fn display_mouse(
        id: u32,
        ev: niruaudio::gui::editor::MouseEvent,
        x: f32,
        y: f32,
        rect: R,
        shared: &Shared,
    ) -> bool {
        display::mouse(id, ev, x, y, rect, shared)
    }
    fn scope_len() -> usize {
        display::SLOTS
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
    fn reduction_db(&self) -> f32 {
        self.synth.last_reduction
    }
    fn tail_samples(&self) -> u32 {
        (self.synth.tail_s * self.shared.sample_rate.get()).min(u32::MAX as f32 / 2.0) as u32
    }
}

niruaudio::export_plugin!(NiruSynth);
