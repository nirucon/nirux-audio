//! NIRUTRIGGER's parameters. A row's position is its id in every format:
//! append only, never reorder or remove a row after a release.
//!
//! The global rows come first (`G_COUNT`): detection, look-ahead, mix,
//! split and the room. Then eight slots of `S_COUNT` rows each
//! (`sp(slot, row)` gives the id).
use crate::detect::{DetectSettings, KeySettings};
use crate::slot::{Mix, Mode, Out, RoundRobin, Slot, SLOTS};
use crate::synth::SynthKind;
use niruaudio::param::{ParamInfo, Unit};

// ---------------------------------------------------------------- globals

pub const SENSITIVITY: usize = 0;
pub const THRESHOLD: usize = 1;
pub const RETRIGGER: usize = 2;
pub const FLAM: usize = 3;
pub const DET_HP: usize = 4;
pub const DET_LP: usize = 5;
pub const KEY_ON: usize = 6;
pub const KEY_MARGIN: usize = 7;
pub const LOOKAHEAD: usize = 8;
pub const MIX: usize = 9;
pub const DUCK: usize = 10;
pub const SPLIT: usize = 11;
pub const CONFIDENCE: usize = 12;
pub const ROOM_SIZE: usize = 13;
pub const OUTPUT: usize = 14;
pub const G_COUNT: usize = 15;

/// Look-ahead choices and their times. 30 ms lets SPLIT and TOM TONE's
/// pitch follow work live exactly (they measure the first 25 ms).
pub const LOOKAHEADS: [&str; 5] = ["0 live", "3 ms", "5 ms", "10 ms", "30 split"];
pub const LOOKAHEAD_MS: [f32; 5] = [0.0, 3.0, 5.0, 10.0, 30.0];

// ---------------------------------------------------------------- slots

pub const S_SOURCE: usize = 0;
pub const S_MODE: usize = 1;
pub const S_LEVEL: usize = 2;
pub const S_PAN: usize = 3;
pub const S_PITCH: usize = 4;
pub const S_FINE: usize = 5;
pub const S_DECAY: usize = 6;
pub const S_TONE: usize = 7;
pub const S_INVERT: usize = 8;
pub const S_ALIGN: usize = 9;
pub const S_ROOM: usize = 10;
pub const S_CURVE: usize = 11;
pub const S_DYN: usize = 12;
pub const S_RR: usize = 13;
pub const S_AUTOGAIN: usize = 14;
pub const S_FILL: usize = 15;
pub const S_FOLLOW: usize = 16;
pub const S_OUT: usize = 17;
pub const S_COUNT: usize = 18;

pub const PARAM_COUNT: usize = G_COUNT + SLOTS * S_COUNT;

/// The id of row `row` of slot `slot`.
pub const fn sp(slot: usize, row: usize) -> usize {
    G_COUNT + slot * S_COUNT + row
}

/// What a slot plays.
pub const SRC_OFF: usize = 0;
pub const SRC_SAMPLE: usize = 1;
pub const SRC_FIRST_SYNTH: usize = 2;
pub const SOURCES: [&str; 7] = ["Off", "Sample", "SUB", "NOISE", "TOM TONE", "CLICK", "BOOM"];
pub const MODES: [&str; 3] = ["Layer", "Replace", "Fill"];
pub const RRS: [&str; 3] = ["Off", "In turn", "Random"];
pub const OUTS: [&str; 2] = ["Main", "Own out"];
/// DECAY at its top is off: the sound's own length.
pub const DECAY_MAX: f32 = 4000.0;

/// The synthetic layer of a source choice.
pub fn synth_of(src: usize) -> Option<SynthKind> {
    src.checked_sub(SRC_FIRST_SYNTH)
        .and_then(|i| SynthKind::ALL.get(i).copied())
}

/// The source choice of a synthetic layer.
pub fn source_of(k: SynthKind) -> usize {
    SRC_FIRST_SYNTH + SynthKind::ALL.iter().position(|x| *x == k).unwrap_or(0)
}

const fn pct(key: &'static str, name: &'static str, short: &'static str, def: f32) -> ParamInfo {
    ParamInfo::float(key, name, short, 0.0, 100.0, def, Unit::Percent)
}

const fn global_rows() -> [ParamInfo; G_COUNT] {
    [
        pct("sensitivity", "Sensitivity", "Sens", 50.0)
            .help("Higher finds softer hits over the ring"),
        ParamInfo::float(
            "threshold",
            "Threshold",
            "Thresh",
            -80.0,
            0.0,
            -40.0,
            Unit::Db,
        )
        .help("Nothing quieter is a hit (the line)"),
        ParamInfo::float(
            "retrigger",
            "Retrigger Guard",
            "Retrig",
            5.0,
            500.0,
            30.0,
            Unit::Ms,
        )
        .skewed(0.4)
        .help("The least time between two hits"),
        ParamInfo::float("flam", "Flam Guard", "Flam", 0.0, 40.0, 0.0, Unit::Ms)
            .off_at_min()
            .help("A flam triggers once, on its main stroke"),
        ParamInfo::float(
            "det_hp",
            "Detector High-pass",
            "Det HP",
            20.0,
            2000.0,
            20.0,
            Unit::Hz,
        )
        .skewed(0.3)
        .off_at_min()
        .help("The detector ignores lows (kick bleed)"),
        ParamInfo::float(
            "det_lp",
            "Detector Low-pass",
            "Det LP",
            200.0,
            20000.0,
            20000.0,
            Unit::Hz,
        )
        .skewed(0.3)
        .off_at_max()
        .help("The detector ignores highs (cymbal bleed)"),
        ParamInfo::toggle("key_on", "Sidechain Key", "Key", false)
            .help("Ignore hits the key track has louder"),
        ParamInfo::float(
            "key_margin",
            "Key Margin",
            "Margin",
            0.0,
            30.0,
            12.0,
            Unit::Db,
        )
        .help("How much harder the key's attack must be to veto"),
        ParamInfo::choice("lookahead", "Look-ahead", "Look", &LOOKAHEADS, 2)
            .help("Exact timing; adds the same latency"),
        pct("mix", "Mix", "Mix", 50.0).help("Original against samples; 50 % both full"),
        ParamInfo::float("duck", "Duck Fade", "Duck", 0.5, 20.0, 2.0, Unit::Ms)
            .skewed(0.5)
            .help("REPLACE: the crossfade before each hit"),
        ParamInfo::toggle("split", "Split", "Split", false)
            .help("Each hit to the slot whose sound it is"),
        pct("confidence", "Split Confidence", "Conf", 10.0)
            .help("Unclear hits under this trigger nothing"),
        pct("room_size", "Room Size", "Room", 40.0).help("The room the slots' sends play in"),
        ParamInfo::float("output", "Output", "Output", -24.0, 12.0, 0.0, Unit::Db)
            .help("Output level"),
    ]
}

macro_rules! slot_rows {
    ($n:literal, $src:expr) => {
        [
            ParamInfo::choice(
                concat!("s", $n, "_source"),
                concat!("Slot ", $n, " Source"),
                concat!("Src", $n),
                &SOURCES,
                $src,
            )
            .help("A sample, a folder, a kit piece or SYNTH"),
            ParamInfo::choice(
                concat!("s", $n, "_mode"),
                concat!("Slot ", $n, " Mode"),
                concat!("Mode", $n),
                &MODES,
                0,
            )
            .help("Layer, replace, or fill soft hits"),
            ParamInfo::float(
                concat!("s", $n, "_level"),
                concat!("Slot ", $n, " Level"),
                concat!("Lvl", $n),
                -60.0,
                12.0,
                0.0,
                Unit::Db,
            )
            .off_at_min()
            .help("The slot's level"),
            ParamInfo::float(
                concat!("s", $n, "_pan"),
                concat!("Slot ", $n, " Pan"),
                concat!("Pan", $n),
                -100.0,
                100.0,
                0.0,
                Unit::Signed,
            )
            .help("The slot's place, left to right"),
            ParamInfo::float(
                concat!("s", $n, "_pitch"),
                concat!("Slot ", $n, " Pitch"),
                concat!("Pitch", $n),
                -24.0,
                24.0,
                0.0,
                Unit::None,
            )
            .help("Pitch in semitones"),
            ParamInfo::float(
                concat!("s", $n, "_fine"),
                concat!("Slot ", $n, " Fine"),
                concat!("Fine", $n),
                -100.0,
                100.0,
                0.0,
                Unit::Signed,
            )
            .help("Fine pitch in cents"),
            ParamInfo::float(
                concat!("s", $n, "_decay"),
                concat!("Slot ", $n, " Decay"),
                concat!("Dec", $n),
                10.0,
                DECAY_MAX,
                DECAY_MAX,
                Unit::Ms,
            )
            .skewed(0.3)
            .off_at_max()
            .help("Fade-out to -60 dB; Off: its own length"),
            ParamInfo::float(
                concat!("s", $n, "_tone"),
                concat!("Slot ", $n, " Tone"),
                concat!("Tone", $n),
                -100.0,
                100.0,
                0.0,
                Unit::Signed,
            )
            .help("Darker or brighter (a tilt at 800 Hz)"),
            ParamInfo::toggle(
                concat!("s", $n, "_invert"),
                concat!("Slot ", $n, " Invert"),
                concat!("Inv", $n),
                false,
            )
            .help("Flip the slot's polarity"),
            ParamInfo::toggle(
                concat!("s", $n, "_align"),
                concat!("Slot ", $n, " Phase Align"),
                concat!("Align", $n),
                false,
            )
            .help("Nudge each hit so the lows sum (30 ms look-ahead live)"),
            pct(
                concat!("s", $n, "_room"),
                concat!("Slot ", $n, " Room"),
                concat!("Room", $n),
                0.0,
            )
            .help("How much goes to the room"),
            ParamInfo::float(
                concat!("s", $n, "_curve"),
                concat!("Slot ", $n, " Velocity Curve"),
                concat!("Curve", $n),
                -100.0,
                100.0,
                0.0,
                Unit::Signed,
            )
            .help("Left lifts soft hits, right favours hard ones"),
            ParamInfo::float(
                concat!("s", $n, "_dynamics"),
                concat!("Slot ", $n, " Dynamics"),
                concat!("Dyn", $n),
                0.0,
                48.0,
                48.0,
                Unit::Db,
            )
            .help("48 dB follows the hits one to one; 0 even"),
            ParamInfo::choice(
                concat!("s", $n, "_rr"),
                concat!("Slot ", $n, " Round Robin"),
                concat!("RR", $n),
                &RRS,
                1,
            )
            .help("How samples of one layer take turns"),
            ParamInfo::toggle(
                concat!("s", $n, "_autogain"),
                concat!("Slot ", $n, " Auto Gain"),
                concat!("AutoG", $n),
                true,
            )
            .help("Each sample peaks where the hit peaked"),
            ParamInfo::float(
                concat!("s", $n, "_fill"),
                concat!("Slot ", $n, " Fill Below"),
                concat!("Fill", $n),
                -80.0,
                0.0,
                -24.0,
                Unit::Db,
            )
            .help("FILL: only hits under this trigger"),
            ParamInfo::toggle(
                concat!("s", $n, "_follow"),
                concat!("Slot ", $n, " Follow Pitch"),
                concat!("Follow", $n),
                true,
            )
            .help("TOM TONE takes each hit's pitch"),
            ParamInfo::choice(
                concat!("s", $n, "_out"),
                concat!("Slot ", $n, " Output"),
                concat!("Out", $n),
                &OUTS,
                0,
            )
            .help("The main mix, or the slot's own output"),
        ]
    };
}

const G: [ParamInfo; G_COUNT] = global_rows();
const S1: [ParamInfo; S_COUNT] = slot_rows!(1, SRC_FIRST_SYNTH);
const S2: [ParamInfo; S_COUNT] = slot_rows!(2, SRC_OFF);
const S3: [ParamInfo; S_COUNT] = slot_rows!(3, SRC_OFF);
const S4: [ParamInfo; S_COUNT] = slot_rows!(4, SRC_OFF);
const S5: [ParamInfo; S_COUNT] = slot_rows!(5, SRC_OFF);
const S6: [ParamInfo; S_COUNT] = slot_rows!(6, SRC_OFF);
const S7: [ParamInfo; S_COUNT] = slot_rows!(7, SRC_OFF);
const S8: [ParamInfo; S_COUNT] = slot_rows!(8, SRC_OFF);

const fn build() -> [ParamInfo; PARAM_COUNT] {
    let mut out = [G[0]; PARAM_COUNT];
    let mut i = 0;
    while i < G_COUNT {
        out[i] = G[i];
        i += 1;
    }
    let mut r = 0;
    while r < S_COUNT {
        out[sp(0, r)] = S1[r];
        out[sp(1, r)] = S2[r];
        out[sp(2, r)] = S3[r];
        out[sp(3, r)] = S4[r];
        out[sp(4, r)] = S5[r];
        out[sp(5, r)] = S6[r];
        out[sp(6, r)] = S7[r];
        out[sp(7, r)] = S8[r];
        r += 1;
    }
    out
}

pub static PARAMS: [ParamInfo; PARAM_COUNT] = build();

/// The default values.
pub fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

/// Text slots (`Plugin::strings`): each slot's sample text (a file, a
/// folder, an SFZ or a kit piece; `samples` module docs). Presets carry
/// them.
pub const STRING_KEYS: [&str; SLOTS] = [
    "slot1_sample",
    "slot2_sample",
    "slot3_sample",
    "slot4_sample",
    "slot5_sample",
    "slot6_sample",
    "slot7_sample",
    "slot8_sample",
];
pub const PRESET_STRINGS: [usize; SLOTS] = [0, 1, 2, 3, 4, 5, 6, 7];

/// The look-ahead in milliseconds for the values.
pub fn lookahead_ms(values: &[f32]) -> f32 {
    LOOKAHEAD_MS[(values[LOOKAHEAD].max(0.0) as usize).min(LOOKAHEADS.len() - 1)]
}

/// The detector's settings from the values.
pub fn detect_settings(v: &[f32]) -> DetectSettings {
    let hp = v[DET_HP];
    let lp = v[DET_LP];
    DetectSettings {
        sensitivity: v[SENSITIVITY] * 0.01,
        threshold_db: v[THRESHOLD],
        retrigger_ms: v[RETRIGGER],
        flam_ms: v[FLAM],
        hp_hz: if hp <= PARAMS[DET_HP].min + 0.01 {
            0.0
        } else {
            hp
        },
        lp_hz: if lp >= PARAMS[DET_LP].max - 0.01 {
            0.0
        } else {
            lp
        },
        key: (v[KEY_ON] >= 0.5).then_some(KeySettings {
            margin_db: v[KEY_MARGIN],
        }),
    }
}

/// The mix from the values.
pub fn mix_of(v: &[f32]) -> Mix {
    Mix {
        mix: v[MIX] * 0.01,
        duck_ms: v[DUCK],
        room_size: v[ROOM_SIZE] * 0.01,
        output_db: v[OUTPUT],
    }
}

/// Slot `i`'s settings from the values, in place (no allocation; the
/// source is left to the caller, it needs the loaded samples).
pub fn slot_into(v: &[f32], i: usize, split: bool, s: &mut Slot) {
    let g = |r: usize| v[sp(i, r)];
    s.mode = Mode::ALL[(g(S_MODE).max(0.0) as usize).min(2)];
    s.class = split.then_some(i as u8);
    s.level_db = g(S_LEVEL);
    s.pan = g(S_PAN) * 0.01;
    s.pitch = g(S_PITCH) + g(S_FINE) * 0.01;
    let d = g(S_DECAY);
    s.decay_ms = if d >= DECAY_MAX - 0.5 { 0.0 } else { d };
    s.tone = g(S_TONE) * 0.01;
    s.invert = g(S_INVERT) >= 0.5;
    s.phase_align = g(S_ALIGN) >= 0.5;
    s.room = g(S_ROOM) * 0.01;
    s.vel_curve = g(S_CURVE) * 0.01;
    s.dyn_range_db = g(S_DYN);
    s.round_robin = match g(S_RR).max(0.0) as usize {
        0 => RoundRobin::Off,
        2 => RoundRobin::Random,
        _ => RoundRobin::Cycle,
    };
    s.auto_gain = g(S_AUTOGAIN) >= 0.5;
    s.fill_below_db = g(S_FILL);
    s.follow_pitch = g(S_FOLLOW) >= 0.5;
    s.out = if g(S_OUT) >= 0.5 { Out::Own } else { Out::Main };
}

/// The values for a slot's settings (the inverse of `slot_into`, without
/// the source).
pub fn slot_values(s: &Slot, i: usize, v: &mut [f32]) {
    let mut set = |r: usize, x: f32| v[sp(i, r)] = PARAMS[sp(i, r)].sanitize(x);
    set(
        S_MODE,
        Mode::ALL.iter().position(|m| *m == s.mode).unwrap_or(0) as f32,
    );
    set(S_LEVEL, s.level_db);
    set(S_PAN, s.pan * 100.0);
    let semis = s.pitch.round();
    set(S_PITCH, semis);
    set(S_FINE, (s.pitch - semis) * 100.0);
    set(
        S_DECAY,
        if s.decay_ms <= 0.0 {
            DECAY_MAX
        } else {
            s.decay_ms
        },
    );
    set(S_TONE, s.tone * 100.0);
    set(S_INVERT, s.invert as u8 as f32);
    set(S_ALIGN, s.phase_align as u8 as f32);
    set(S_ROOM, s.room * 100.0);
    set(S_CURVE, s.vel_curve * 100.0);
    set(S_DYN, s.dyn_range_db);
    set(
        S_RR,
        match s.round_robin {
            RoundRobin::Off => 0.0,
            RoundRobin::Cycle => 1.0,
            RoundRobin::Random => 2.0,
        },
    );
    set(S_AUTOGAIN, s.auto_gain as u8 as f32);
    set(S_FILL, s.fill_below_db);
    set(S_FOLLOW, s.follow_pitch as u8 as f32);
    set(S_OUT, (s.out == Out::Own) as u8 as f32);
}
