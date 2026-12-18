//! NIRUMOOD: a classic analog synthesizer in the style of the American
//! ladder-filter synths, on one front panel.
//!
//! Three band-limited oscillators (osc 3 doubles as a slow modulation
//! source), noise and a feedback path into a mixer that drives a 24 dB
//! transistor ladder (zero-delay feedback, saturating, self-oscillating and
//! key tracked) at twice the sample rate, two snappy contours, glide, an LFO,
//! a tempo-locked filter SWEEP, mono, legato, paraphonic and poly voices
//! with unison, an arpeggiator and a small chorus, echo and space. CLAP and
//! VST3.
pub mod arp;
pub mod display;
pub mod dsp;
pub mod engine;
pub mod fx;
pub mod params;
#[cfg(test)]
mod tests;
pub mod voice;

use engine::Engine;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::hw::{knob, HwKnob};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo, PluginKind};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-ladder-fat-bass.toml"),
    include_str!("../presets/03-sub-cellar.toml"),
    include_str!("../presets/04-doom-monolith-bass.toml"),
    include_str!("../presets/05-acid-grave.toml"),
    include_str!("../presets/06-cold-wave-pick.toml"),
    include_str!("../presets/07-deathrock-drive-bass.toml"),
    include_str!("../presets/08-noir-upright-pluck.toml"),
    include_str!("../presets/09-berlin-root-bass.toml"),
    include_str!("../presets/10-night-drive-bass.toml"),
    include_str!("../presets/11-rust-furnace-bass.toml"),
    include_str!("../presets/12-ritual-drum-bass.toml"),
    include_str!("../presets/13-glide-serpent-bass.toml"),
    include_str!("../presets/14-feedback-sludge.toml"),
    include_str!("../presets/15-wobble-dirge-bass.toml"),
    include_str!("../presets/16-solo-glide-lead.toml"),
    include_str!("../presets/17-torn-signal-lead.toml"),
    include_str!("../presets/18-noir-theremin.toml"),
    include_str!("../presets/19-gothic-wail-lead.toml"),
    include_str!("../presets/20-neon-unison-lead.toml"),
    include_str!("../presets/21-berlin-flute-lead.toml"),
    include_str!("../presets/22-howling-iron-lead.toml"),
    include_str!("../presets/23-whistling-ladder.toml"),
    include_str!("../presets/24-pagan-horn-lead.toml"),
    include_str!("../presets/25-cold-steel-lead.toml"),
    include_str!("../presets/26-dread-siren-lead.toml"),
    include_str!("../presets/27-octave-bite-lead.toml"),
    include_str!("../presets/28-berlin-pulse-arp.toml"),
    include_str!("../presets/29-cathedral-sequencer.toml"),
    include_str!("../presets/30-kosmische-ostinato.toml"),
    include_str!("../presets/31-coldwave-arp-lines.toml"),
    include_str!("../presets/32-synthwave-runner.toml"),
    include_str!("../presets/33-random-crypt-arp.toml"),
    include_str!("../presets/34-down-into-the-well.toml"),
    include_str!("../presets/35-ritual-fire-arp.toml"),
    include_str!("../presets/36-sixteenth-dread.toml"),
    include_str!("../presets/37-legato-slide-arp.toml"),
    include_str!("../presets/38-night-bus-arp.toml"),
    include_str!("../presets/39-tangent-machine.toml"),
    include_str!("../presets/40-ladder-string-machine.toml"),
    include_str!("../presets/41-funeral-velvet-pad.toml"),
    include_str!("../presets/42-cold-mist-pad.toml"),
    include_str!("../presets/43-synthwave-horizon-pad.toml"),
    include_str!("../presets/44-paraphonic-choir-ghost.toml"),
    include_str!("../presets/45-noir-smoke-strings.toml"),
    include_str!("../presets/46-breathing-fog-pad.toml"),
    include_str!("../presets/47-bleak-choir-strings.toml"),
    include_str!("../presets/48-iron-curtain-pad.toml"),
    include_str!("../presets/49-ancestral-hall-pad.toml"),
    include_str!("../presets/50-brass-section-stab.toml"),
    include_str!("../presets/51-black-brass-swell.toml"),
    include_str!("../presets/52-mono-brass-lead.toml"),
    include_str!("../presets/53-synth-clav-pluck.toml"),
    include_str!("../presets/54-ladder-organ.toml"),
    include_str!("../presets/55-glass-bell-keys.toml"),
    include_str!("../presets/56-electric-noir-keys.toml"),
    include_str!("../presets/57-retro-poly-stab.toml"),
    include_str!("../presets/58-funeral-harmonium.toml"),
    include_str!("../presets/59-quarter-pump-sweep.toml"),
    include_str!("../presets/60-eighth-note-throb.toml"),
    include_str!("../presets/61-berlin-steps-filter.toml"),
    include_str!("../presets/62-gallop-gate.toml"),
    include_str!("../presets/63-ritual-heartbeat.toml"),
    include_str!("../presets/64-stutter-machine.toml"),
    include_str!("../presets/65-cascade-rain.toml"),
    include_str!("../presets/66-rising-tide-saw.toml"),
    include_str!("../presets/67-falling-ash-saw.toml"),
    include_str!("../presets/68-stereo-spiral.toml"),
    include_str!("../presets/69-random-static-hold.toml"),
    include_str!("../presets/70-smoke-drift-random.toml"),
    include_str!("../presets/71-dotted-pulse-wave.toml"),
    include_str!("../presets/72-triplet-shiver.toml"),
    include_str!("../presets/73-four-bar-bloom.toml"),
    include_str!("../presets/74-pulse-eight-gate.toml"),
    include_str!("../presets/75-rise-sixteen-build.toml"),
    include_str!("../presets/76-abyssal-ladder-drone.toml"),
    include_str!("../presets/77-wind-over-barrows.toml"),
    include_str!("../presets/78-ocean-of-ash.toml"),
    include_str!("../presets/79-monastery-hum.toml"),
    include_str!("../presets/80-death-industrial-hum.toml"),
    include_str!("../presets/81-shortwave-void.toml"),
    include_str!("../presets/82-self-oscillating-choir.toml"),
    include_str!("../presets/83-catacomb-breath.toml"),
    include_str!("../presets/84-black-sun-drone.toml"),
    include_str!("../presets/85-ladder-kick.toml"),
    include_str!("../presets/86-ritual-tom.toml"),
    include_str!("../presets/87-iron-snare-hiss.toml"),
    include_str!("../presets/88-rusted-hat.toml"),
    include_str!("../presets/89-signal-zap.toml"),
    include_str!("../presets/90-thunder-roll.toml"),
    include_str!("../presets/91-siren-from-the-fog.toml"),
    include_str!("../presets/92-geiger-crackle.toml"),
    include_str!("../presets/93-pagan-clap.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUMOOD",
    slug: "nirumood",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Classic analog ladder-filter synthesizer: fat basses, leads, sequences and tempo-synced filter sweeps",
    clap_id: "io.github.nirucon.nirumood",
    clap_features: &["instrument", "synthesizer", "stereo"],
    vst3_cid: [
        0x57, 0xbb, 0x25, 0x9b, 0x85, 0xe4, 0x41, 0x59, 0x22, 0x3e, 0x62, 0x1c, 0xae, 0x96, 0x67,
        0x94,
    ],
    vst3_category: "Instrument|Synth",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirumood",
    lv2_class: "lv2:InstrumentPlugin",
};

pub const WIDTH: f32 = 1120.0;
pub const HEIGHT: f32 = 486.0;
const KNOB: f32 = 28.0;
const BIG: f32 = 40.0;
const PITCH: f32 = 46.0;
/// The knob pitch in the lower band.
const PITCH2: f32 = 44.0;
const ROW: f32 = 62.0;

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

fn width(caption: f32, cols: usize) -> f32 {
    16.0 + caption + PITCH * cols as f32
}

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let mut w: Vec<Widget> = Vec::new();
    let mut captions: Vec<Widget> = Vec::new();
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
    let toggle = |w: &mut Vec<Widget>, param: usize, cx: f32, cy: f32, wd: f32, label| {
        w.push(Widget::Toggle {
            param,
            rect: R::new(cx - wd * 0.5, cy - 10.0, wd, 20.0),
            label,
        })
    };
    let cx = |gx: f32, cap: f32, c: usize| gx + 8.0 + cap + PITCH * (c as f32 + 0.5);

    // ---- band 1: oscillators, mixer, filter, contours, the scope
    let (y1, h1) = (56.0, 226.0);
    let row1 = |r: usize| y1 + 50.0 + ROW * r as f32;
    let osc_cap = 38.0;
    let filt_pitch = 56.0;
    let widths = [
        width(osc_cap, 4),
        width(0.0, 2),
        16.0 + filt_pitch * 3.0,
        width(40.0, 4),
        300.0,
    ];
    let xs = row_of(&widths);
    // Oscillators.
    group(&mut w, xs[0], y1, widths[0], h1, "OSCILLATORS");
    captions.push(Widget::Display {
        rect: R::new(xs[0] + 10.0, row1(0) - 31.0, osc_cap, ROW * 3.0),
        id: display::CAPTION,
    });
    for o in 0..3 {
        let b = O1_WAVE + o * OSC_STRIDE;
        for (c, (p, l)) in [(b, "Wave"), (b + 1, "Range"), (b + 2, "Tune")]
            .into_iter()
            .enumerate()
        {
            knob(&mut w, p, cx(xs[0], osc_cap, c), row1(o), l);
        }
    }
    let tx = cx(xs[0], osc_cap, 3);
    toggle(&mut w, O3_KBD, tx, row1(2) - 13.0, 40.0, "Kbd");
    toggle(&mut w, O3_LOW, tx, row1(2) + 13.0, 40.0, "Low");
    // Mixer.
    group(&mut w, xs[1], y1, widths[1], h1, "MIXER");
    for (r, (p, l)) in [
        (O1_LEVEL, "Osc 1"),
        (O2_LEVEL, "Osc 2"),
        (O3_LEVEL, "Osc 3"),
    ]
    .into_iter()
    .enumerate()
    {
        knob(&mut w, p, cx(xs[1], 0.0, 0), row1(r), l);
    }
    for (r, (p, l)) in [
        (NOISE_LEVEL, "Noise"),
        (NOISE_COLOR, "Color"),
        (FEEDBACK, "Feedback"),
    ]
    .into_iter()
    .enumerate()
    {
        knob(&mut w, p, cx(xs[1], 0.0, 1), row1(r), l);
    }
    // Filter: three big knobs, then the smaller settings.
    group(&mut w, xs[2], y1, widths[2], h1, "FILTER");
    let fx_ = |c: usize| xs[2] + 8.0 + filt_pitch * (c as f32 + 0.5);
    let big_y = y1 + 56.0;
    for (c, (p, l)) in [
        (CUTOFF, "Cutoff"),
        (EMPHASIS, "Emphasis"),
        (CONTOUR, "Contour"),
    ]
    .into_iter()
    .enumerate()
    {
        w.push(Widget::Knob {
            param: p,
            x: fx_(c),
            y: big_y,
            size: BIG,
            label: l,
        });
    }
    let fr1 = big_y + 70.0;
    let fr2 = fr1 + ROW;
    knob(&mut w, KEY_TRACK, fx_(0), fr1, "Key Trk");
    knob(&mut w, FILTER_MODE, fx_(1), fr1, "Slope");
    knob(&mut w, DRIVE, fx_(2), fr1, "Drive");
    knob(&mut w, VEL_FILTER, fx_(0), fr2, "Velocity");
    toggle(
        &mut w,
        BASS_COMP,
        (fx_(1) + fx_(2)) * 0.5,
        fr2,
        84.0,
        "Bass Comp",
    );
    // Contours.
    group(&mut w, xs[3], y1, widths[3], h1, "CONTOURS");
    captions.push(Widget::Display {
        rect: R::new(xs[3] + 10.0, row1(0) - 31.0, 40.0, ROW * 3.0),
        id: display::CAPTION + 1,
    });
    for (k, base) in [F_ATTACK, A_ATTACK].into_iter().enumerate() {
        for (c, l) in ["Attack", "Decay", "Sustain", "Release"]
            .into_iter()
            .enumerate()
        {
            knob(&mut w, base + c, cx(xs[3], 40.0, c), row1(k), l);
        }
    }
    toggle(
        &mut w,
        DECAY_REL,
        (cx(xs[3], 40.0, 0) + cx(xs[3], 40.0, 1)) * 0.5,
        row1(2),
        84.0,
        "Decay Rel",
    );
    knob(&mut w, VEL_AMP, cx(xs[3], 40.0, 3), row1(2), "Velocity");
    // The scope.
    w.push(Widget::Display {
        rect: R::new(xs[4], y1, widths[4], h1),
        id: display::MAIN,
    });

    // ---- band 2: modulation, sweep, voice, arpeggiator, effects, output
    let (y2, h2) = (y1 + h1 + 8.0, 178.0);
    let row2 = |r: usize| y2 + 50.0 + 66.0 * r as f32;
    let w2 = |cols: usize| 16.0 + PITCH2 * cols as f32;
    let cx2 = |gx: f32, c: usize| gx + 8.0 + PITCH2 * (c as f32 + 0.5);
    let widths = [w2(5), w2(4), w2(4), w2(3), w2(4), 96.0];
    let xs = row_of(&widths);
    let cells = |w: &mut Vec<Widget>, gx: f32, rows: &[&[(usize, &'static str)]]| {
        for (r, row) in rows.iter().enumerate() {
            for (c, (p, l)) in row.iter().enumerate() {
                if *p != usize::MAX {
                    knob(w, *p, cx2(gx, c), row2(r), l);
                }
            }
        }
    };
    group(&mut w, xs[0], y2, widths[0], h2, "MODULATION");
    cells(
        &mut w,
        xs[0],
        &[
            &[
                (MOD_SRC, "Source"),
                (LFO_SHAPE, "Shape"),
                (LFO_RATE, "Rate"),
                (LFO_SYNC, "Sync"),
                (MOD_WHEEL, "Wheel"),
            ],
            &[
                (MOD_PITCH, "Pitch"),
                (MOD_FILTER, "Filter"),
                (MOD_PW, "Pulse W"),
                (MOD_AMP, "Amp"),
            ],
        ],
    );
    group(&mut w, xs[1], y2, widths[1], h2, "SWEEP");
    cells(
        &mut w,
        xs[1],
        &[
            &[
                (SWEEP_SHAPE, "Shape"),
                (SWEEP_RATE, "Rate"),
                (SWEEP_FREE, "Free"),
                (SWEEP_PATTERN, "Pattern"),
            ],
            &[
                (SWEEP_DEPTH, "Depth"),
                (SWEEP_AMP, "Amp Gate"),
                (SWEEP_PHASE, "Stereo"),
                (SWEEP_SMOOTH, "Smooth"),
            ],
        ],
    );
    group(&mut w, xs[2], y2, widths[2], h2, "VOICE");
    cells(
        &mut w,
        xs[2],
        &[
            &[
                (VOICE_MODE, "Mode"),
                (VOICES, "Voices"),
                (UNISON, "Unison"),
                (DETUNE, "Detune"),
            ],
            &[
                (GLIDE, "Glide"),
                (GLIDE_MODE, "Glide By"),
                (BEND_RANGE, "Bend"),
                (VINTAGE, "Vintage"),
            ],
        ],
    );
    group(&mut w, xs[3], y2, widths[3], h2, "ARPEGGIATOR");
    cells(
        &mut w,
        xs[3],
        &[
            &[(ARP_MODE, "Mode"), (ARP_RATE, "Rate"), (ARP_OCT, "Octaves")],
            &[(ARP_GATE, "Gate")],
        ],
    );
    toggle(
        &mut w,
        ARP_LATCH,
        (cx2(xs[3], 1) + cx2(xs[3], 2)) * 0.5,
        row2(1),
        64.0,
        "Latch",
    );
    group(&mut w, xs[4], y2, widths[4], h2, "FX");
    cells(
        &mut w,
        xs[4],
        &[
            &[
                (CHORUS_MODE, "Chorus"),
                (CHORUS_MIX, "Ch Mix"),
                (DELAY_TIME, "Echo"),
                (DELAY_FEEDBACK, "Repeats"),
            ],
            &[
                (SPACE_MODE, "Space"),
                (SPACE_DECAY, "Decay"),
                (SPACE_MIX, "Sp Mix"),
                (DELAY_MIX, "Echo Mix"),
            ],
        ],
    );
    group(&mut w, xs[5], y2, widths[5], h2, "OUTPUT");
    let ox = xs[5] + widths[5] * 0.5;
    w.push(Widget::Knob {
        param: OUTPUT,
        x: ox,
        y: y2 + 60.0,
        size: BIG,
        label: "Level",
    });
    toggle(&mut w, LIMITER, ox, y2 + 122.0, 70.0, "Limiter");
    w.push(Widget::Reduction {
        rect: R::new(ox - 30.0, y2 + 148.0, 60.0, 9.0),
    });
    w.extend(captions);
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "ANALOG LADDER SYNTHESIZER",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruMood {
    pub engine: Engine,
    shared: Arc<Shared>,
}

/// The eight hardware knobs (CC 70 to 77, `niruaudio::hw`): the filter
/// (cutoff, emphasis, contour, its decay), the amp's release, glide, the
/// space and the output.
pub static HW_KNOBS: [HwKnob; 8] = [
    knob(CUTOFF, "Cutoff"),
    knob(EMPHASIS, "Emphasis"),
    knob(CONTOUR, "Contour"),
    knob(F_DECAY, "Flt decay"),
    knob(A_RELEASE, "Release"),
    knob(GLIDE, "Glide"),
    knob(SPACE_MIX, "Space"),
    knob(OUTPUT, "Output"),
];

impl Plugin for NiruMood {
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
        NiruMood {
            engine: Engine::new(sr.max(8000.0)),
            shared,
        }
    }
    fn reset(&mut self) {
        self.engine.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.engine.process(values, &ctx.transport, ctx.notes, l, r);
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
    fn display_help(id: u32, x: f32, y: f32, rect: R, _shared: &Shared) -> Option<String> {
        if id == display::MAIN {
            display::help(x, y, rect)
        } else {
            None
        }
    }
    fn reduction_db(&self) -> f32 {
        self.engine.last_reduction
    }
    fn tail_samples(&self) -> u32 {
        (self.engine.tail_s * self.engine.sample_rate()).min(u32::MAX as f32 / 2.0) as u32
    }
}

niruaudio::export_plugin!(NiruMood);
