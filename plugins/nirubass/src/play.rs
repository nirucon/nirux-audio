//! The bassist (NIRUBASS 0.1.0): turns MIDI into [`StringEvent`]s the way
//! a bass player plays them.
//!
//! - **String and fret.** Each note goes where a player's hand would put
//!   it: the lowest sensible position, the least hand movement, open
//!   strings where they are natural, the same position for the rest of a
//!   riff. A string can be locked for a note (keyswitch or CC 20).
//! - **Between notes.** A new note on a string stops the last one there;
//!   notes on other strings ring on. A note played while another is held
//!   on a string it can reach becomes a hammer-on, a pull-off or a slide
//!   (by the interval; notes that start together are a chord). Letting
//!   go of the top note of a hammer-on pulls off back to the one still
//!   held. Open strings left ringing are damped by the hand when the next
//!   note is elsewhere (unless the sustain pedal, CC 64, lets them ring).
//! - **Articulations.** Palm mute, dead notes, harmonics, slides in and
//!   out, forced hammer-on and slide, a plain pluck: keyswitches from C6
//!   up, far above F#0 so they never collide with a note, held while the
//!   note starts (or, for SLIDE OUT, while it ends). Palm mute also from
//!   CC 21 and dead notes from very low velocities (`Rules::dead_below`).
//! - **Humanize.** Timing (only later, never early, up to 6 ms at full),
//!   velocity and pluck position vary a little; the fingers (or the pick
//!   strokes) alternate, so no two attacks are ever the same.
//! - **Range.** It follows the tuning: a note below the lowest string is
//!   played an octave up or skipped (`Rules::low_notes`); a note above
//!   the neck comes down by octaves.
//!
//! [`tab`] runs the same decisions over a clip's notes without sound, for
//! the string and fret labels in NIRUDAW's Edit view.
//!
//! Real time: [`Bassist::midi`] only queues the event; every decision is
//! made in [`Bassist::advance`], where the block's events are put in a
//! fixed order (keyswitches before the notes they shape, note-offs
//! before note-ons at the same offset), so the result does not depend on
//! the order a host sends simultaneous events in. No allocation after
//! `new`, deterministic from `reset`.
use crate::perform::{
    EventSink, LegatoKind, NoiseKind, Performer, PlayConfig, StringEvent, Style, FRETS, MAX_STRINGS,
};
use niruaudio::plugin::{Note, NoteKind};
use std::collections::VecDeque;

// ----- keyswitches and controllers -----

/// The first keyswitch (C6). Keys from here up never sound.
pub const KS_FIRST: u8 = 84;
/// C6: palm mute.
pub const KS_PALM: u8 = 84;
/// C#6: a dead note.
pub const KS_DEAD: u8 = 85;
/// D6: a natural harmonic.
pub const KS_HARMONIC: u8 = 86;
/// D#6: hammer-on or pull-off from the note still held, at any interval
/// in reach and even when the notes start together.
pub const KS_HAMMER: u8 = 87;
/// E6: slide into the note from a few frets away.
pub const KS_SLIDE_IN: u8 = 88;
/// F6: slide down and off at the end of the note.
pub const KS_SLIDE_OUT: u8 = 89;
/// F#6: slide from the note still held.
pub const KS_SLIDE: u8 = 90;
/// G6: pluck, never legato.
pub const KS_PLUCK: u8 = 91;
/// G#6: let ring (as the sustain pedal).
pub const KS_RING: u8 = 92;
/// C7 to E7: lock string 1 (the lowest) to 5.
pub const KS_STRING: u8 = 96;
/// String lock: 0 automatic, then five zones for strings 1 to 5.
pub const CC_STRING: u8 = 20;
/// Palm mute amount 0..1 for the notes that start.
pub const CC_PALM: u8 = 21;
/// Sustain: let notes ring after their note-off.
pub const CC_RING: u8 = 64;

/// The keyswitches as the piano roll names them (CLAP note names and
/// REAPER's note name file too).
pub const KEYSWITCH_NAMES: &[(u8, &str)] = &[
    (KS_PALM, "PALM MUTE"),
    (KS_DEAD, "DEAD NOTE"),
    (KS_HARMONIC, "HARMONIC"),
    (KS_HAMMER, "HAMMER / PULL"),
    (KS_SLIDE_IN, "SLIDE IN"),
    (KS_SLIDE_OUT, "SLIDE OUT"),
    (KS_SLIDE, "SLIDE"),
    (KS_PLUCK, "PLUCK"),
    (KS_RING, "LET RING"),
    (KS_STRING, "STRING 1 (LOW)"),
    (KS_STRING + 1, "STRING 2"),
    (KS_STRING + 2, "STRING 3"),
    (KS_STRING + 3, "STRING 4"),
    (KS_STRING + 4, "STRING 5"),
];

/// A key that shapes notes instead of playing one.
pub fn is_keyswitch(key: u8) -> bool {
    key >= KS_FIRST
}

/// Hand positions a natural harmonic can be found at: (node, semitones
/// above the open string).
const HARMONICS: [(u8, u8); 5] = [(2, 12), (3, 19), (4, 24), (5, 28), (6, 31)];
/// The longest timing push at Humanize 1 (ms).
const HUMANIZE_MS: f32 = 6.0;
/// Frets the hand covers without moving (index to little finger).
const SPAN: u8 = 3;
/// MIDI events queued per block; more are dropped (a flood).
const INBOX: usize = 1024;
/// Events waiting for a later block (humanized timing).
const QUEUE: usize = 1024;

// ----- rules -----

pub use crate::perform::LowNotes;

/// How the bassist decides between notes (the playing settings beside
/// the [`PlayConfig`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    /// Overlapping notes in reach become legato (hammer, pull, slide).
    pub legato: bool,
    /// The widest hammer-on or pull-off (semitones).
    pub hammer_max: u8,
    /// The widest legato slide (semitones). Fourths, fifths and octaves
    /// wider than `hammer_max` stay double stops unless SLIDE is held.
    pub slide_max: u8,
    /// Notes starting closer than this (ms) are a chord, never legato.
    pub chord_ms: f32,
    /// Velocities (1..127) below this are dead notes; 0 turns it off.
    pub dead_below: u8,
    pub low_notes: LowNotes,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            legato: true,
            hammer_max: 4,
            slide_max: 12,
            chord_ms: 30.0,
            dead_below: 8,
            low_notes: LowNotes::OctaveUp,
        }
    }
}

// ----- the plugin's controls -----

/// The voices in the Voice parameter's order (the table in NOTES.md).
pub const VOICES: [&str; 7] = [
    "P-BASS FINGER",
    "P-BASS PICK",
    "RICKENBACKER FINGER",
    "RICKENBACKER PICK",
    "JAZZ BASS",
    "P-BASS FLATWOUND",
    "FRETLESS",
];
/// The voices played with a pick.
pub const PICK_VOICES: [usize; 2] = [1, 3];
/// The fretless voice.
pub const FRETLESS_VOICE: usize = 6;

/// The performer's settings from the plugin's parameter values, read by
/// key (`tuning`, `strings`, `voice`, `position`, `mute`, `humanize`,
/// `bend_range`, `legato`, `dead_below`, `low_notes`); a missing one keeps
/// its default. Shared by the plugin and NIRUDAW (its string and fret
/// labels), so both decide alike.
pub fn setup(params: &[niruaudio::param::ParamInfo], values: &[f32]) -> (PlayConfig, Rules) {
    // NIRUBASS's own table: the engine's reading of it (the Pluck and
    // Bend Range scales), so NIRUDAW decides exactly as the plugin plays.
    if params.len() == crate::params::COUNT
        && params
            .iter()
            .zip(crate::params::PARAMS.iter())
            .all(|(a, b)| a.key == b.key)
    {
        let cfg = crate::engine::Settings::from_values(values).play_config(48000.0);
        return (cfg, rules_of(&cfg, Rules::default()));
    }
    let get = |key: &str| {
        params
            .iter()
            .position(|p| p.key == key)
            .and_then(|i| values.get(i).map(|v| (*v, params[i].max)))
    };
    // A 0..1 amount, from a percent parameter too.
    let unit = |key: &str, d: f32| {
        get(key)
            .map(|(v, max)| if max > 1.0 { v / 100.0 } else { v })
            .unwrap_or(d)
    };
    let index = |key: &str| get(key).map(|(v, _)| v.round().max(0.0) as usize);
    let d = PlayConfig::default();
    let r = Rules::default();
    let tuning = crate::perform::Tuning::from_index(index("tuning").unwrap_or(0));
    let strings = if index("strings").unwrap_or(0) >= 1 {
        5
    } else {
        4
    };
    let voice = index("voice").unwrap_or(0);
    let cfg = PlayConfig {
        layout: crate::perform::Layout::new(tuning, strings),
        style: if PICK_VOICES.contains(&voice) {
            Style::Pick
        } else {
            Style::Finger
        },
        position: get("position")
            .map(|(v, max)| if max > 1.0 { v / 100.0 } else { v })
            .unwrap_or(d.position),
        palm_mute: unit("mute", d.palm_mute),
        humanize: unit("humanize", d.humanize),
        bend_range: get("bend_range").map(|v| v.0).unwrap_or(d.bend_range),
        fretless: voice == FRETLESS_VOICE,
        ..d
    };
    let rules = Rules {
        legato: index("legato").map(|i| i >= 1).unwrap_or(r.legato),
        dead_below: get("dead_below")
            .map(|v| v.0.round().clamp(0.0, 127.0) as u8)
            .unwrap_or(r.dead_below),
        low_notes: match index("low_notes") {
            Some(1) => LowNotes::Skip,
            Some(_) => LowNotes::OctaveUp,
            None => r.low_notes,
        },
        ..r
    };
    let cfg = PlayConfig {
        legato: rules.legato,
        dead_below: rules.dead_below,
        low_notes: rules.low_notes,
        ..cfg
    };
    (cfg, rules)
}

/// `rules` with the playing settings the config carries (Legato, Dead
/// Below, Low Notes).
pub fn rules_of(cfg: &PlayConfig, rules: Rules) -> Rules {
    Rules {
        legato: cfg.legato,
        dead_below: cfg.dead_below,
        low_notes: cfg.low_notes,
        ..rules
    }
}

// ----- the tab -----

/// How a note was played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Art {
    Pluck,
    PalmMute,
    Dead,
    /// A natural harmonic at this node (2 = 12th fret, 3 = 7th ...).
    Harmonic(u8),
    Hammer,
    Pull,
    /// A legato slide from the note before.
    Slide,
    /// Plucked a few frets away and slid in.
    SlideIn,
}

impl Art {
    /// The short label NIRUDAW draws (empty for a plain pluck).
    pub fn label(self) -> &'static str {
        match self {
            Art::Pluck => "",
            Art::PalmMute => "PM",
            Art::Dead => "X",
            Art::Harmonic(_) => "<>",
            Art::Hammer => "H",
            Art::Pull => "P",
            Art::Slide => "/",
            Art::SlideIn => "/>",
        }
    }
}

/// Where and how one note was played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabNote {
    /// 0 is the lowest string.
    pub string: u8,
    /// The fret (for a harmonic: where the finger touches).
    pub fret: u8,
    pub art: Art,
    /// Played an octave or more away from the written key to fit.
    pub moved: bool,
    /// Slid off at the end (SLIDE OUT).
    pub slide_out: bool,
}

/// A note of a clip for [`tab`]: start and end in seconds (any steady
/// unit works for everything but `Rules::chord_ms`), key, velocity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabIn {
    pub start: f64,
    pub end: f64,
    pub key: u8,
    pub vel: u8,
}

/// What the bassist does with every note of a clip (and its controllers:
/// time, CC number, value 0..1): one entry per note in `notes` order; None for keyswitches and notes it skips (out of
/// range with `LowNotes::Skip`, see [`skipped`]).
pub fn tab(
    notes: &[TabIn],
    ccs: &[(f64, u8, f32)],
    cfg: &PlayConfig,
    rules: &Rules,
) -> Vec<Option<TabNote>> {
    // (time, order, index, 0 off / 1 on / 2 controller)
    let mut ev: Vec<(f64, u8, usize, u8)> = Vec::with_capacity(notes.len() * 2 + ccs.len());
    for (i, n) in notes.iter().enumerate() {
        ev.push((n.start, order(n.key, true), i, 1));
        ev.push((n.end.max(n.start), order(n.key, false), i, 0));
    }
    for (i, c) in ccs.iter().enumerate() {
        ev.push((c.0, 2, i, 2));
    }
    ev.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut hand = Hand::new(*cfg, *rules);
    let mut out = vec![None; notes.len()];
    let mut sink = |_: Emit| {};
    for (t, _, i, what) in ev {
        if what == 2 {
            hand.cc(ccs[i].1, ccs[i].2, &mut sink);
            continue;
        }
        let n = notes[i];
        if what == 1 {
            hand.last = None;
            hand.note_on(n.key, n.vel as f32 / 127.0, t, &mut sink);
            out[i] = hand.last.take();
        } else {
            hand.last_slid = false;
            hand.note_off(n.key, t, &mut sink);
            if hand.last_slid {
                if let Some(o) = out[i].as_mut() {
                    o.slide_out = true;
                }
            }
        }
    }
    out
}

/// The notes [`tab`] leaves silent: playing keys below the lowest string
/// with `LowNotes::Skip`.
pub fn skipped(key: u8, cfg: &PlayConfig, rules: &Rules) -> bool {
    !is_keyswitch(key) && rules.low_notes == LowNotes::Skip && key < cfg.layout.open_key(0)
}

/// Same-time events in this order: keyswitches let go, keyswitches
/// pressed, controllers, notes let go, notes pressed.
fn order(key: u8, on: bool) -> u8 {
    match (is_keyswitch(key), on) {
        (true, false) => 0,
        (true, true) => 1,
        (false, false) => 3,
        (false, true) => 4,
    }
}

// ----- the hand: every decision, without time keeping -----

/// What the hand sends.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Emit {
    Ev(StringEvent),
    Bend(u8, f32),
}

#[derive(Clone, Copy, Debug, Default)]
struct Str {
    /// The key whose note sounds on the string.
    owner: Option<u8>,
    fret: u8,
    sounding: bool,
    /// Let go (or never stopped) but still ringing: an open string, or
    /// a note held by the pedal.
    ringing: bool,
    /// Keys still held on this string under the sounding one (legato),
    /// for the pull-off back when the top one is let go.
    stack: [u8; 4],
    depth: u8,
    /// The last attack (velocity, position): never two the same.
    attack: (f32, f32),
}

#[derive(Clone, Copy, Debug)]
struct KeyOn {
    /// 255: not on a string (skipped, or a keyswitch).
    string: u8,
    fret: u8,
    on_t: f64,
    /// How many note-ons are held on this key.
    count: u8,
    slide_out: bool,
}

impl Default for KeyOn {
    fn default() -> Self {
        KeyOn {
            string: 255,
            fret: 0,
            on_t: 0.0,
            count: 0,
            slide_out: false,
        }
    }
}

struct Hand {
    cfg: PlayConfig,
    rules: Rules,
    strs: [Str; MAX_STRINGS],
    keys: [KeyOn; 128],
    /// Keyswitches held (index key - KS_FIRST).
    ks: [bool; 128 - KS_FIRST as usize],
    lock_cc: Option<u8>,
    palm_cc: f32,
    ring_cc: bool,
    /// The fret under the index finger (1 = first position).
    pos: u8,
    last_string: Option<u8>,
    /// When the last fretted note was let go, and where.
    last_off: f64,
    last_fret: u8,
    rng: u32,
    /// Alternating fingers (or pick strokes).
    alt: bool,
    /// The pitch wheel in semitones.
    bend: f32,
    /// The decision about the last note-on (for `tab`).
    last: Option<TabNote>,
    /// The last note-off slid off.
    last_slid: bool,
}

const SEED: u32 = 0x5eed_ba55;

impl Hand {
    fn new(cfg: PlayConfig, rules: Rules) -> Hand {
        Hand {
            cfg,
            rules,
            strs: [Str::default(); MAX_STRINGS],
            keys: [KeyOn::default(); 128],
            ks: [false; 128 - KS_FIRST as usize],
            lock_cc: None,
            palm_cc: 0.0,
            ring_cc: false,
            pos: 1,
            last_string: None,
            last_off: -1.0,
            last_fret: 0,
            rng: SEED,
            alt: false,
            bend: 0.0,
            last: None,
            last_slid: false,
        }
    }

    fn reset(&mut self) {
        *self = Hand::new(self.cfg, self.rules);
    }

    /// 0..1, deterministic.
    fn rand(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    fn held(&self, key: u8) -> bool {
        is_keyswitch(key) && self.ks[(key - KS_FIRST) as usize]
    }

    fn n(&self) -> usize {
        self.cfg.layout.strings.clamp(1, MAX_STRINGS)
    }

    fn fret_on(&self, s: usize, key: u8) -> Option<u8> {
        let open = self.cfg.layout.open_key(s);
        (key >= open && key - open <= FRETS).then(|| key - open)
    }

    /// The string the keyswitches or CC 20 lock the next note to.
    fn lock(&self) -> Option<usize> {
        let n = self.n();
        (0..n)
            .find(|&s| self.held(KS_STRING + s as u8))
            .or(self.lock_cc.map(|s| s as usize).filter(|&s| s < n))
    }

    /// How awkward `fret` on string `s` is from where the hand is.
    fn cost(&self, s: usize, fret: u8, key: u8) -> f32 {
        let mut c = 0.0;
        if fret == 0 {
            // An open string: the hand stays where it is.
            c += 0.6;
        } else {
            let lo = self.pos.max(1) as f32;
            let hi = lo + SPAN as f32;
            let f = fret as f32;
            if f < lo {
                c += 1.0 + (lo - f) * 0.5;
            } else if f > hi {
                c += 1.0 + (f - hi) * 0.5;
            }
            // The lowest sensible position.
            c += f * 0.06;
        }
        let st = &self.strs[s];
        if st.sounding
            && st
                .owner
                .is_some_and(|k| k != key && self.keys[k as usize].count > 0)
        {
            // A held note keeps ringing: a double stop goes elsewhere.
            c += 6.0;
        }
        if let Some(l) = self.last_string {
            c += (s as f32 - l as f32).abs() * 0.25;
        }
        c
    }

    /// The string and fret for `key` (`fretted`: not an open string, to
    /// slide in to).
    fn choose(&self, key: u8, lock: Option<usize>, fretted: bool) -> Option<(usize, u8)> {
        if let Some(l) = lock {
            if let Some(f) = self.fret_on(l, key).filter(|&f| !fretted || f > 0) {
                return Some((l, f));
            }
        }
        let mut best: Option<(usize, u8, f32)> = None;
        for s in 0..self.n() {
            if let Some(f) = self.fret_on(s, key).filter(|&f| !fretted || f > 0) {
                let c = self.cost(s, f, key);
                if best.is_none_or(|b| c < b.2 - 1e-6) {
                    best = Some((s, f, c));
                }
            }
        }
        best.map(|b| (b.0, b.1))
    }

    /// The hand follows a fretted note.
    fn move_to(&mut self, fret: u8) {
        if fret == 0 {
            return;
        }
        if fret < self.pos {
            self.pos = fret;
        } else if fret > self.pos + SPAN {
            self.pos = fret - SPAN;
        }
        self.pos = self.pos.max(1);
    }

    fn slide_ms(&self, semis: u8) -> f32 {
        if self.cfg.fretless {
            45.0 + 9.0 * semis as f32
        } else {
            55.0 + 7.0 * semis as f32
        }
    }

    /// A legato move to `key` from the most recent note still held on a
    /// string that reaches it.
    fn legato(&self, key: u8, t: f64, lock: Option<usize>) -> Option<(usize, u8, LegatoKind)> {
        let force_hammer = self.held(KS_HAMMER);
        let force_slide = self.held(KS_SLIDE);
        if self.held(KS_PLUCK) || !(self.rules.legato || force_hammer || force_slide) {
            return None;
        }
        // The held notes on strings that reach the key, the most recent
        // first.
        let mut best: Option<(usize, f64, u8)> = None;
        for s in 0..self.n() {
            let st = &self.strs[s];
            let Some(k) = st.owner.filter(|&k| st.sounding && k != key) else {
                continue;
            };
            let ko = &self.keys[k as usize];
            if ko.count == 0 || lock.is_some_and(|l| l != s) {
                continue;
            }
            let Some(f) = self.fret_on(s, key) else {
                continue;
            };
            if best.is_none_or(|b| ko.on_t > b.1) {
                best = Some((s, ko.on_t, f));
            }
        }
        let (s, on_t, f) = best?;
        let from = self.strs[s].fret;
        if f == from {
            return None;
        }
        let a = (f as i32 - from as i32).unsigned_abs() as u8;
        let up = f > from;
        let ms = self.slide_ms(a);
        let forced = force_hammer || force_slide;
        if !forced && (t - on_t) * 1000.0 < self.rules.chord_ms as f64 {
            return None;
        }
        let kind = if force_slide {
            LegatoKind::Slide { ms }
        } else if force_hammer || a <= self.rules.hammer_max {
            if self.cfg.fretless {
                LegatoKind::Slide { ms }
            } else if up {
                LegatoKind::Hammer
            } else {
                LegatoKind::Pull
            }
        } else if a <= self.rules.slide_max && !matches!(a, 5 | 7 | 12) {
            LegatoKind::Slide { ms }
        } else {
            return None;
        };
        Some((s, f, kind))
    }

    /// A natural harmonic sounding `key`: (string, node, touch fret).
    fn harmonic(&self, key: u8, lock: Option<usize>) -> Option<(usize, u8, u8)> {
        let mut best: Option<(usize, u8, u8, f32)> = None;
        for s in 0..self.n() {
            if lock.is_some_and(|l| l != s) {
                continue;
            }
            let open = self.cfg.layout.open_key(s);
            for (rank, &(node, semis)) in HARMONICS.iter().enumerate() {
                if open + semis == key {
                    let touch = match node {
                        2 => 12,
                        3 => 7,
                        4 => 5,
                        5 => 4,
                        _ => 3,
                    };
                    let c = rank as f32 * 2.0
                        + self
                            .last_string
                            .map(|l| (s as f32 - l as f32).abs() * 0.25)
                            .unwrap_or(0.0);
                    if best.is_none_or(|b| c < b.3) {
                        best = Some((s, node, touch, c));
                    }
                }
            }
        }
        best.map(|b| (b.0, b.1, b.2))
    }

    /// The written key brought into the bass's range (None: skipped).
    fn fit(&self, key: u8) -> Option<(u8, bool)> {
        let (lo, _) = self.cfg.layout.range();
        let top = self.cfg.layout.open_key(self.n() - 1) + FRETS;
        let mut k = key;
        let mut moved = false;
        while k < lo {
            if self.rules.low_notes == LowNotes::Skip {
                return None;
            }
            k += 12;
            moved = true;
        }
        while k > top {
            k -= 12;
            moved = true;
        }
        Some((k, moved))
    }

    fn velocity(&mut self, v: f32) -> f32 {
        let h = self.cfg.humanize.clamp(0.0, 1.0);
        let r = self.rand();
        (v * (1.0 + (r - 0.5) * 0.14 * h)).clamp(0.02, 1.0)
    }

    /// The pluck: velocity and position with humanize, the alternating
    /// fingers (or strokes), and never the same attack twice in a row.
    fn attack(&mut self, s: usize, v: f32) -> (f32, f32) {
        let h = self.cfg.humanize.clamp(0.0, 1.0);
        let mut v = self.velocity(v);
        let r = self.rand();
        let base = self.cfg.position.clamp(0.02, 0.5);
        let mut p = base * (1.0 + (r - 0.5) * 0.25 * h);
        self.alt = !self.alt;
        match self.cfg.style {
            // Index and middle finger land a little apart.
            Style::Finger => p += if self.alt { 0.006 } else { -0.004 },
            // The upstroke is a touch lighter.
            Style::Pick => {
                if !self.alt {
                    v *= 0.96;
                    p += 0.003;
                }
            }
        }
        let last = self.strs[s].attack;
        if (last.0 - v).abs() < 1e-3 && (last.1 - p).abs() < 1e-3 {
            p += 0.004;
        }
        let p = p.clamp(0.02, 0.5);
        self.strs[s].attack = (v, p);
        (v, p)
    }

    /// Damp open strings left ringing elsewhere (the hand lands on them
    /// when the next note is played), unless notes are let ring.
    fn damp_others(&mut self, except: usize, out: &mut impl FnMut(Emit)) {
        if self.ring_cc || self.held(KS_RING) {
            return;
        }
        let mut any = false;
        for s in 0..self.n() {
            let st = &mut self.strs[s];
            if s != except && st.ringing {
                st.ringing = false;
                st.sounding = false;
                out(Emit::Ev(StringEvent::Mute {
                    string: s as u8,
                    ms: 35.0,
                }));
                any = true;
            }
        }
        if any && self.rand() < 0.3 {
            out(Emit::Ev(StringEvent::Noise {
                kind: NoiseKind::HandMute,
            }));
        }
    }

    fn take(&mut self, s: usize, key: u8, fret: u8, t: f64) {
        // The note it replaces on the string is choked by the new one.
        let st = &mut self.strs[s];
        if let Some(old) = st.owner.filter(|&o| o != key) {
            let ko = &mut self.keys[old as usize];
            if ko.string == s as u8 {
                ko.string = 255;
            }
        }
        st.owner = Some(key);
        st.fret = fret;
        st.sounding = true;
        st.ringing = false;
        st.depth = 0;
        let ko = &mut self.keys[key as usize];
        ko.string = s as u8;
        ko.fret = fret;
        ko.on_t = t;
        self.last_string = Some(s as u8);
        self.move_to(fret);
    }

    fn note_on(&mut self, key: u8, vel: f32, t: f64, out: &mut impl FnMut(Emit)) {
        if is_keyswitch(key) {
            self.ks[(key - KS_FIRST) as usize] = true;
            return;
        }
        let ko = &mut self.keys[key as usize];
        ko.count = ko.count.saturating_add(1);
        // The same key again while it is held: the same string.
        let again = (ko.count > 1 && (ko.string as usize) < MAX_STRINGS).then_some(ko.string);
        let Some((k, moved)) = self.fit(key) else {
            self.keys[key as usize].string = 255;
            return;
        };
        self.keys[key as usize].slide_out = self.held(KS_SLIDE_OUT);
        let lock = self
            .lock()
            .or(again.map(|s| s as usize).filter(|&s| s < self.n()));
        let v127 = (vel * 127.0).round() as u8;
        let dead = self.held(KS_DEAD) || (v127 > 0 && v127 < self.rules.dead_below);
        let note = |string: usize, fret: u8, art: Art| TabNote {
            string: string as u8,
            fret,
            art,
            moved,
            slide_out: false,
        };
        // A harmonic.
        if self.held(KS_HARMONIC) && !dead {
            if let Some((s, node, touch)) = self.harmonic(k, lock) {
                self.damp_others(s, out);
                let v = self.velocity(vel);
                out(Emit::Ev(StringEvent::Harmonic {
                    string: s as u8,
                    node,
                    velocity: v,
                }));
                self.take(s, key, 0, t);
                self.last = Some(note(s, touch, Art::Harmonic(node)));
                return;
            }
        }
        // Legato from a held note.
        if !dead {
            if let Some((s, f, kind)) = self.legato(k, t, lock) {
                let st = &mut self.strs[s];
                if let Some(o) = st.owner {
                    if (st.depth as usize) < st.stack.len() {
                        st.stack[st.depth as usize] = o;
                        st.depth += 1;
                    }
                }
                self.squeak(f, t, out);
                out(Emit::Ev(StringEvent::Legato {
                    string: s as u8,
                    to_semitone: f,
                    kind,
                }));
                // The note under it stays held on the string (`stack`).
                let st = &mut self.strs[s];
                st.owner = Some(key);
                st.fret = f;
                let ko = &mut self.keys[key as usize];
                ko.string = s as u8;
                ko.fret = f;
                ko.on_t = t;
                self.last_string = Some(s as u8);
                self.move_to(f);
                self.bend_string(s, out);
                let art = match kind {
                    LegatoKind::Hammer => Art::Hammer,
                    LegatoKind::Pull => Art::Pull,
                    LegatoKind::Slide { .. } => Art::Slide,
                };
                self.last = Some(note(s, f, art));
                return;
            }
        }
        // A plucked note.
        let slide_in = self.held(KS_SLIDE_IN);
        let Some((s, f)) = self
            .choose(k, lock, slide_in)
            .or_else(|| self.choose(k, lock, false))
        else {
            self.keys[key as usize].string = 255;
            return;
        };
        self.damp_others(s, out);
        self.squeak(f, t, out);
        let (v, p) = self.attack(s, vel);
        if dead {
            out(Emit::Ev(StringEvent::Dead {
                string: s as u8,
                velocity: v,
            }));
            self.take(s, key, f, t);
            self.last = Some(note(s, f, Art::Dead));
            return;
        }
        let palm_ks = self.held(KS_PALM);
        let palm = self
            .cfg
            .palm_mute
            .max(self.palm_cc)
            .max(if palm_ks { 0.85 } else { 0.0 })
            .clamp(0.0, 1.0);
        // Slide in from three frets below (from above near the nut).
        let from = if !slide_in {
            f
        } else if f >= 3 {
            f - 3
        } else {
            (f + 3).min(FRETS)
        };
        out(Emit::Ev(StringEvent::Pluck {
            string: s as u8,
            semitone: from,
            velocity: v,
            position: p,
            style: self.cfg.style,
            palm_mute: palm,
        }));
        self.bend_string(s, out);
        if slide_in {
            out(Emit::Ev(StringEvent::Legato {
                string: s as u8,
                to_semitone: f,
                kind: LegatoKind::Slide { ms: 70.0 },
            }));
        }
        self.take(s, key, f, t);
        let art = if slide_in {
            Art::SlideIn
        } else if palm >= 0.5 {
            Art::PalmMute
        } else {
            Art::Pluck
        };
        self.last = Some(note(s, f, art));
    }

    /// A finger squeak when the hand moves along the wound strings soon
    /// after the last note.
    fn squeak(&mut self, fret: u8, t: f64, out: &mut impl FnMut(Emit)) {
        if fret == 0 {
            return;
        }
        let shift = (fret as i32 - self.last_fret as i32).abs();
        let soon = t - self.last_off < 0.25;
        self.last_fret = fret;
        if shift >= 3 && soon {
            let chance = 0.25 + 0.3 * self.cfg.humanize.clamp(0.0, 1.0);
            if self.rand() < chance {
                out(Emit::Ev(StringEvent::Noise {
                    kind: NoiseKind::FretSqueak,
                }));
            }
        }
    }

    fn bend_string(&mut self, s: usize, out: &mut impl FnMut(Emit)) {
        if self.bend != 0.0 {
            out(Emit::Bend(s as u8, self.bend));
        }
    }

    fn note_off(&mut self, key: u8, t: f64, out: &mut impl FnMut(Emit)) {
        if is_keyswitch(key) {
            self.ks[(key - KS_FIRST) as usize] = false;
            return;
        }
        let ks_out = self.held(KS_SLIDE_OUT);
        let ring = self.ring_cc || self.held(KS_RING);
        let ko = &mut self.keys[key as usize];
        if ko.count > 1 {
            // Another note-on of the same key is still held.
            ko.count -= 1;
            return;
        }
        ko.count = 0;
        let slide_out = ko.slide_out || ks_out;
        let s = ko.string;
        ko.string = 255;
        if s as usize >= self.n() {
            return;
        }
        let s = s as usize;
        // Off the legato stack, if it was under the sounding note.
        let st = &mut self.strs[s];
        if let Some(i) = st.stack[..st.depth as usize].iter().position(|&k| k == key) {
            st.stack.copy_within(i + 1..st.depth as usize, i);
            st.depth -= 1;
        }
        if st.owner != Some(key) || !st.sounding {
            return;
        }
        // Back to the note still held under it (a pull-off, or a hammer
        // when it was higher).
        loop {
            let st = &mut self.strs[s];
            if st.depth == 0 {
                break;
            }
            st.depth -= 1;
            let k = st.stack[st.depth as usize];
            let from = st.fret;
            let back = self.keys[k as usize];
            if back.count == 0 || back.string != s as u8 {
                continue;
            }
            let kind = if self.cfg.fretless {
                LegatoKind::Slide {
                    ms: self.slide_ms((back.fret as i32 - from as i32).unsigned_abs() as u8),
                }
            } else if back.fret < from {
                LegatoKind::Pull
            } else {
                LegatoKind::Hammer
            };
            out(Emit::Ev(StringEvent::Legato {
                string: s as u8,
                to_semitone: back.fret,
                kind,
            }));
            let st = &mut self.strs[s];
            st.owner = Some(k);
            st.fret = back.fret;
            self.move_to(back.fret);
            return;
        }
        let st = &mut self.strs[s];
        let fret = st.fret;
        if slide_out {
            out(Emit::Ev(StringEvent::SlideOut {
                string: s as u8,
                ms: 160.0,
            }));
            st.sounding = false;
            st.ringing = false;
            self.last_slid = true;
        } else if ring {
            // The pedal holds it: it rings until played again or the
            // pedal comes up.
            st.ringing = true;
            return;
        } else if fret == 0 {
            // An open string rings on until the hand damps it.
            out(Emit::Ev(StringEvent::Release { string: s as u8 }));
            st.ringing = true;
        } else {
            out(Emit::Ev(StringEvent::Release { string: s as u8 }));
            st.sounding = false;
            st.ringing = false;
            let chance = 0.1 + 0.15 * self.cfg.humanize.clamp(0.0, 1.0);
            if self.rand() < chance {
                out(Emit::Ev(StringEvent::Noise {
                    kind: NoiseKind::StringRelease,
                }));
            }
        }
        if fret > 0 {
            self.last_off = t;
        }
    }

    fn cc(&mut self, cc: u8, v: f32, out: &mut impl FnMut(Emit)) {
        match cc {
            CC_STRING => {
                let x = (v * 127.0).round() as u8;
                self.lock_cc = (x > 0).then(|| ((x - 1) / 26).min(4));
            }
            CC_PALM => self.palm_cc = v.clamp(0.0, 1.0),
            CC_RING => {
                let on = v >= 0.5;
                if self.ring_cc && !on {
                    // Pedal up: what only the pedal held stops.
                    for s in 0..self.n() {
                        let st = &mut self.strs[s];
                        let held = st.owner.is_some_and(|k| self.keys[k as usize].count > 0);
                        if st.ringing && !held {
                            st.ringing = false;
                            st.sounding = false;
                            out(Emit::Ev(StringEvent::Release { string: s as u8 }));
                        }
                    }
                }
                self.ring_cc = on;
            }
            _ => {}
        }
    }

    fn pitch_bend(&mut self, b: f32, out: &mut impl FnMut(Emit)) {
        self.bend = b.clamp(-1.0, 1.0) * self.cfg.bend_range;
        for s in 0..self.n() {
            if self.strs[s].sounding {
                out(Emit::Bend(s as u8, self.bend));
            }
        }
    }

    /// All notes off: every string let go (the open ones ring).
    fn all_off(&mut self, out: &mut impl FnMut(Emit)) {
        for s in 0..self.n() {
            let st = &mut self.strs[s];
            if st.sounding && !st.ringing {
                out(Emit::Ev(StringEvent::Release { string: s as u8 }));
            }
            st.sounding = false;
            st.ringing = false;
            st.owner = None;
            st.depth = 0;
        }
        for k in self.keys.iter_mut() {
            *k = KeyOn::default();
        }
        self.ks = [false; 128 - KS_FIRST as usize];
    }
}

// ----- the performer -----

/// The bassist on the audio thread: [`Performer`] for the engine.
pub struct Bassist {
    hand: Hand,
    rate: f32,
    /// Samples since `reset`.
    now: u64,
    inbox: Vec<Note>,
    /// Events and when (samples since `reset`), in time order.
    queue: VecDeque<(u64, Emit)>,
    /// The latest time in the queue: humanized events never overtake.
    last_t: u64,
    /// The timing push of each held key (samples).
    delay: [u32; 128],
}

impl Bassist {
    pub fn new(sample_rate: f32) -> Bassist {
        Bassist {
            hand: Hand::new(PlayConfig::default(), Rules::default()),
            rate: sample_rate.max(1.0),
            now: 0,
            inbox: Vec::with_capacity(INBOX),
            queue: VecDeque::with_capacity(QUEUE),
            last_t: 0,
            delay: [0; 128],
        }
    }

    /// The playing rules (legato, dead notes, low notes).
    pub fn set_rules(&mut self, rules: &Rules) {
        self.hand.rules = *rules;
    }

    pub fn rules(&self) -> Rules {
        self.hand.rules
    }

    fn push(&mut self, at: u64, e: Emit) {
        let at = at.max(self.last_t);
        self.last_t = at;
        if self.queue.len() < QUEUE {
            self.queue.push_back((at, e));
        }
    }

    fn run(&mut self, n: Note, sink: &mut dyn EventSink) {
        let t = self.now + n.offset as u64;
        let secs = t as f64 / self.rate as f64;
        let mut buf = [None; 16];
        let mut len = 0usize;
        let mut collect = |e: Emit| {
            if len < buf.len() {
                buf[len] = Some(e);
                len += 1;
            }
        };
        let mut at = t;
        match n.kind {
            NoteKind::On { key, velocity } => {
                if !is_keyswitch(key) {
                    let h = self.hand.cfg.humanize.clamp(0.0, 1.0);
                    let d = (self.hand.rand() * HUMANIZE_MS * h * 0.001 * self.rate) as u32;
                    self.delay[key as usize] = d;
                    at += d as u64;
                }
                self.hand.note_on(key, velocity, secs, &mut collect);
            }
            NoteKind::Off { key, .. } => {
                at += self.delay[key as usize] as u64;
                self.hand.note_off(key, secs, &mut collect);
            }
            NoteKind::Choke { key } => {
                // A choke stops the note at once.
                let s = self.hand.keys[key as usize].string;
                if (s as usize) < self.hand.n() {
                    collect(Emit::Ev(StringEvent::Mute { string: s, ms: 5.0 }));
                }
                self.hand.note_off(key, secs, &mut |_| {});
            }
            NoteKind::Bend(b) => self.hand.pitch_bend(b, &mut collect),
            NoteKind::Cc(c, v) => self.hand.cc(c, v, &mut collect),
            NoteKind::AllOff { sound } => {
                if sound {
                    self.queue.clear();
                    self.last_t = t;
                    self.hand.all_off(&mut |_| {});
                    sink.all_off(n.offset, true);
                    return;
                }
                self.hand.all_off(&mut collect);
                sink.all_off(n.offset, false);
            }
            _ => {}
        }
        for e in buf.into_iter().take(len).flatten() {
            self.push(at, e);
        }
    }
}

impl Performer for Bassist {
    fn reset(&mut self) {
        self.hand.reset();
        self.now = 0;
        self.inbox.clear();
        self.queue.clear();
        self.last_t = 0;
        self.delay = [0; 128];
    }

    fn configure(&mut self, config: &PlayConfig) {
        if config.sample_rate > 0.0 {
            self.rate = config.sample_rate;
        }
        if config.layout != self.hand.cfg.layout {
            // Another bass: nothing is held on its strings.
            self.hand.cfg = *config;
            self.hand.reset();
        }
        self.hand.cfg = *config;
        self.hand.rules = rules_of(config, self.hand.rules);
    }

    fn midi(&mut self, note: &Note, _sink: &mut dyn EventSink) {
        if self.inbox.len() < INBOX {
            self.inbox.push(*note);
        }
    }

    fn advance(&mut self, frames: u32, sink: &mut dyn EventSink) {
        // A fixed order at each offset (see the module).
        let class = |n: &Note| -> (u32, u8) {
            let c = match n.kind {
                NoteKind::Off { key, .. } | NoteKind::Choke { key } => order(key, false),
                NoteKind::On { key, .. } => order(key, true),
                _ => 2,
            };
            (n.offset, c)
        };
        let mut inbox = std::mem::take(&mut self.inbox);
        niruaudio::plugin::sort_events(&mut inbox, class);
        for n in inbox.iter() {
            self.run(*n, sink);
        }
        inbox.clear();
        self.inbox = inbox;
        let end = self.now + frames as u64;
        while let Some(&(at, e)) = self.queue.front() {
            if at >= end {
                break;
            }
            self.queue.pop_front();
            let off = at.saturating_sub(self.now) as u32;
            match e {
                Emit::Ev(ev) => sink.event(off, ev),
                Emit::Bend(s, b) => sink.bend(off, s, b),
            }
        }
        self.now = end;
    }
}

#[cfg(test)]
#[path = "play_tests.rs"]
mod tests;
