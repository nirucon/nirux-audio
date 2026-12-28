//! 1.12.0 bass-follow: BASS FOLLOW writes a bass line as an ordinary
//! MIDI clip, from the band: the rhythm of a drum track's kick (NIRUDRUMS
//! MIDI or recorded drums) or of a guitar's hits and chugs, and the
//! pitch of the guitar's roots, a MIDI track's chords or the song's key
//! with a chord picked per part. It runs only when asked (the dialog's
//! APPLY or `nirudaw bass-follow --apply`), as one undo step, and the
//! line is the owner's to edit from then on.
//!
//! Everything here is pure: `detect` reads audio (kick hits, guitar hits
//! with their palm mutes and roots), `source` turns the project's tracks
//! into [`Hit`]s and [`Chord`]s, [`generate`] plays a [`Style`] over
//! them. The dialog (`ui/cliptools/bassfollow.rs`) and the command
//! (`bassfollow::cli`) call the same functions, so they agree note for
//! note.
//!
//! **Range.** Every played note is kept inside the chosen NIRUBASS tuning
//! ([`Bass`]): never below the lowest open string, never above the top
//! string's 24th fret; a note outside goes up or down by octaves.
//!
//! **Articulations.** With KEYSWITCHES on (the default on a NIRUBASS
//! track), palm-muted chugs and slides into a chord change get the
//! keyswitches of `arts` (one table, C6 and up).
use crate::model::Note;
use crate::tempo::TempoMap;

pub mod arts;
pub mod cli;
pub mod detect;
pub mod source;

const EPS: f64 = 1e-9;

// ------------------------------------------------------------------ types

/// A hit of the rhythm source: when (beats), how hard (1..127) and
/// whether it is a palm-muted chug.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub beat: f64,
    pub vel: u8,
    pub chug: bool,
}

/// A chord's quality, for the fifth and the passing tones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    /// A power chord (root and fifth): the key decides the third.
    Power,
    Major,
    Minor,
    Dim,
}

/// A stretch with one root: `start..end` (beats), the pitch class the
/// bass plays (0..11, 0 = C; a slash chord's bass note), and how sure
/// the detection is (0..1; 1 for MIDI and the key).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chord {
    pub start: f64,
    pub end: f64,
    pub root: u8,
    pub quality: Quality,
    pub conf: f32,
}

/// The key: its tonic (0..11) and scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub tonic: u8,
    pub scale: &'static crate::scales::Scale,
}

impl Key {
    /// "E minor".
    pub fn name(&self) -> String {
        format!("{} {}", pc_name(self.tonic), self.scale.name.to_lowercase())
    }

    /// Whether pitch class `pc` is in the key.
    pub fn has(&self, pc: u8) -> bool {
        let d = (pc as i32 - self.tonic as i32).rem_euclid(12) as u8;
        self.scale.steps.contains(&d)
    }

    /// The key's minor (natural) on `tonic`.
    pub fn minor(tonic: u8) -> Key {
        Key {
            tonic: tonic % 12,
            scale: crate::scales::find("minor").unwrap_or(&crate::scales::all()[1]),
        }
    }

    /// The quality of the chord the key builds on `pc` (its third and
    /// fifth from the scale; a root outside the key is a power chord).
    pub fn quality_on(&self, pc: u8) -> Quality {
        if !self.has(pc) {
            return Quality::Power;
        }
        let has = |i: i32| self.has(((pc as i32 + i).rem_euclid(12)) as u8);
        match (has(3), has(4), has(7), has(6)) {
            (_, true, true, _) => Quality::Major,
            (true, _, true, _) => Quality::Minor,
            (true, _, false, true) => Quality::Dim,
            _ => Quality::Power,
        }
    }
}

/// Note names from C, sharps (the suite's names).
pub fn pc_name(pc: u8) -> &'static str {
    niruaudio::music::NOTE_NAMES[pc as usize % 12]
}

/// "B0", "F#1".
pub fn key_name(key: u8) -> String {
    niruaudio::music::note_name(key)
}

/// A pitch class from a note name: "E", "F#", "Gb", "bb" (None: not a
/// note name). Returns the class and the letters used.
pub fn parse_pc(s: &str) -> Option<(u8, usize)> {
    let mut c = s.chars();
    let base = match c.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    match c.next() {
        Some('#') | Some('♯') => Some(((base + 1) % 12, 2)),
        Some('b') | Some('♭') => Some(((base + 11) % 12, 2)),
        _ => Some((base, 1)),
    }
}

/// A chord name of the LYRICS & CHORDS lane ("Em", "F#5", "C/G",
/// "Bbmaj7", "Dsus4"): the bass note (the slash note when there is one)
/// and the quality. None: not a chord.
pub fn parse_chord(text: &str) -> Option<(u8, Quality)> {
    let t = text.trim();
    let (main, slash) = match t.split_once('/') {
        Some((m, s)) => (m.trim(), parse_pc(s.trim()).map(|x| x.0)),
        None => (t, None),
    };
    let (root, used) = parse_pc(main)?;
    let at = main
        .char_indices()
        .nth(used)
        .map(|(i, _)| i)
        .unwrap_or(main.len());
    let orig = &main[at..];
    let rest = orig.to_ascii_lowercase();
    let q = if orig.starts_with('M') || rest.starts_with("maj") {
        Quality::Major
    } else if rest.starts_with('5') {
        Quality::Power
    } else if rest.starts_with("dim") || rest.starts_with('°') || rest.starts_with("m7b5") {
        Quality::Dim
    } else if rest.starts_with('m') || rest.starts_with('-') {
        Quality::Minor
    } else if rest.is_empty()
        || rest.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | '(' | ' '))
        || rest.starts_with("sus")
        || rest.starts_with("add")
        || rest.starts_with("aug")
    {
        Quality::Major
    } else {
        return None;
    };
    Some((slash.unwrap_or(root), q))
}

/// A key as the SONG row writes it ("D minor", "F# phrygian", "Em",
/// "A"): None when it says nothing.
pub fn parse_key(text: &str) -> Option<Key> {
    let t = text.trim();
    let (tonic, used) = parse_pc(t)?;
    let rest = t[t
        .char_indices()
        .nth(used)
        .map(|(i, _)| i)
        .unwrap_or(t.len())..]
        .trim();
    let scale = if rest.is_empty() {
        crate::scales::find("major")?
    } else if rest == "m" || rest.eq_ignore_ascii_case("min") {
        crate::scales::find("minor")?
    } else if rest.eq_ignore_ascii_case("maj") {
        crate::scales::find("major")?
    } else {
        crate::scales::find(rest)?
    };
    Some(Key { tonic, scale })
}

// --------------------------------------------------------------- settings

/// What the line plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// A note on every kick.
    FollowKick,
    /// The guitar's rhythm and roots (chugs palm-muted).
    DoubleGuitar,
    /// Long notes, one per chord, with natural releases.
    DoomHold,
    /// Eighth notes on the root.
    EighthsDrive,
    /// Root and fifth.
    RootFifth,
    /// Passing tones in the key.
    PostRock,
    /// A walking line.
    Walking,
}

/// STYLE's names (`Style::ALL` order).
pub const STYLES: [&str; 7] = [
    "FOLLOW KICK",
    "DOUBLE GUITAR",
    "DOOM HOLD",
    "EIGHTHS DRIVE",
    "ROOT AND FIFTH",
    "POST-ROCK MELODIC",
    "WALKING",
];

impl Style {
    pub const ALL: [Style; 7] = [
        Style::FollowKick,
        Style::DoubleGuitar,
        Style::DoomHold,
        Style::EighthsDrive,
        Style::RootFifth,
        Style::PostRock,
        Style::Walking,
    ];

    pub fn of(i: usize) -> Style {
        Self::ALL[i.min(Self::ALL.len() - 1)]
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    pub fn name(self) -> &'static str {
        STYLES[self.index()]
    }

    /// From a command line word ("follow-kick", "doom", "walking" ...).
    pub fn parse(s: &str) -> Option<Style> {
        let n: String = s
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        Some(match n.as_str() {
            "followkick" | "kick" => Style::FollowKick,
            "doubleguitar" | "guitar" | "double" => Style::DoubleGuitar,
            "doomhold" | "doom" | "hold" => Style::DoomHold,
            "eighthsdrive" | "eighths" | "drive" | "eights" => Style::EighthsDrive,
            "rootandfifth" | "rootfifth" | "fifths" | "fifth" => Style::RootFifth,
            "postrockmelodic" | "postrock" | "melodic" => Style::PostRock,
            "walking" | "walk" => Style::Walking,
            _ => return None,
        })
    }

    /// The octave AUTO picks: the low register for the heavy styles, one
    /// up for the melodic ones.
    pub fn auto_octave(self) -> Octave {
        match self {
            Style::PostRock | Style::Walking => Octave::Mid,
            _ => Octave::Low,
        }
    }

    /// The density the style starts with.
    pub fn density(self) -> f32 {
        match self {
            Style::DoomHold => 0.2,
            _ => 0.5,
        }
    }

    /// Whether the style plays on the rhythm source's hits (the others
    /// keep their own grid and only take accents from it).
    pub fn on_hits(self) -> bool {
        matches!(
            self,
            Style::FollowKick | Style::DoubleGuitar | Style::RootFifth
        )
    }
}

/// OCTAVE: where the roots sit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Octave {
    /// The style's own (LOW or MID).
    Auto,
    /// The lowest root the bass has.
    Low,
    /// An octave up.
    Mid,
    /// Two octaves up.
    High,
    /// Low, with octave pops on the off-beats.
    Pops,
}

/// OCTAVE's names.
pub const OCTAVES: [&str; 5] = ["AUTO", "LOW", "MID", "HIGH", "LOW + OCTAVE POPS"];

impl Octave {
    pub const ALL: [Octave; 5] = [
        Octave::Auto,
        Octave::Low,
        Octave::Mid,
        Octave::High,
        Octave::Pops,
    ];

    pub fn of(i: usize) -> Octave {
        Self::ALL[i.min(Self::ALL.len() - 1)]
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    pub fn parse(s: &str) -> Option<Octave> {
        Some(match s.to_ascii_lowercase().as_str() {
            "auto" => Octave::Auto,
            "low" => Octave::Low,
            "mid" | "middle" => Octave::Mid,
            "high" => Octave::High,
            "pops" | "low-pops" | "octave-pops" => Octave::Pops,
            _ => return None,
        })
    }

    /// Octaves above the lowest root.
    fn up(self) -> i32 {
        match self {
            Octave::Mid => 1,
            Octave::High => 2,
            _ => 0,
        }
    }
}

/// The bass the line is for: a NIRUBASS tuning (0 E, 1 B, 2 F#; each a
/// fourth below the last) and its strings (4 or 5), as NIRUBASS's
/// `perform::Layout`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bass {
    pub tuning: u8,
    pub strings: u8,
}

/// TUNING's names (`Bass::of` order).
pub const TUNINGS: [&str; 6] = [
    "E, 4 STRINGS",
    "E, 5 STRINGS",
    "B, 4 STRINGS",
    "B, 5 STRINGS",
    "F#, 4 STRINGS",
    "F#, 5 STRINGS",
];

/// Frets on the neck (NIRUBASS's `perform::FRETS`).
pub const FRETS: u8 = 24;

impl Default for Bass {
    fn default() -> Self {
        Bass {
            tuning: 0,
            strings: 4,
        }
    }
}

impl Bass {
    pub fn of(i: usize) -> Bass {
        let i = i.min(TUNINGS.len() - 1);
        Bass {
            tuning: (i / 2) as u8,
            strings: if i % 2 == 1 { 5 } else { 4 },
        }
    }

    pub fn index(self) -> usize {
        self.tuning.min(2) as usize * 2 + usize::from(self.strings >= 5)
    }

    pub fn name(self) -> &'static str {
        TUNINGS[self.index()]
    }

    /// "E4", "e5", "B", "F#5", "fs4" (no number: 4 strings).
    pub fn parse(s: &str) -> Option<Bass> {
        let t = s.trim().to_ascii_lowercase().replace([' ', '-', ','], "");
        let (tun, rest) = if let Some(r) = t.strip_prefix("f#").or(t.strip_prefix("fs")) {
            (2, r)
        } else if let Some(r) = t.strip_prefix('b') {
            (1, r)
        } else {
            (0, t.strip_prefix('e')?)
        };
        let strings = match rest.trim_end_matches("strings").trim_end_matches("string") {
            "" | "4" => 4,
            "5" => 5,
            _ => return None,
        };
        Some(Bass {
            tuning: tun,
            strings,
        })
    }

    /// The open strings' MIDI keys, lowest first (E1 = 28, B0 = 23,
    /// F#0 = 18).
    pub fn open_keys(self) -> Vec<u8> {
        let low = match (self.tuning, self.strings >= 5) {
            (0, false) => 28,
            (0, true) | (1, _) => 23,
            _ => 18,
        };
        (0..self.strings.clamp(4, 5)).map(|i| low + 5 * i).collect()
    }

    /// The lowest and highest key the bass plays.
    pub fn range(self) -> (u8, u8) {
        let k = self.open_keys();
        (k[0], k[k.len() - 1] + FRETS)
    }
}

/// Every setting of a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub style: Style,
    /// 0..1: what DENSITY does is the style's (fewer to more notes).
    pub density: f32,
    pub octave: Octave,
    /// A fill on the last beat (two at high density) before each part.
    pub fills: bool,
    /// 0..1: up to 12 ms of timing and 12 of velocity, the same every
    /// time for a seed.
    pub humanize: f32,
    /// 0..1: how strictly it follows the source (1: every hit where it
    /// was played and every root change; 0: on the grid, short changes
    /// and unsure roots left out).
    pub strict: f32,
    pub bass: Bass,
    /// The articulation keyswitches written (`arts`).
    pub keyswitches: bool,
    pub seed: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            style: Style::FollowKick,
            density: 0.5,
            octave: Octave::Auto,
            fills: true,
            humanize: 0.15,
            strict: 0.75,
            bass: Bass::default(),
            keyswitches: true,
            seed: 1,
        }
    }
}

/// What a line is played from: the rhythm hits and the chords (beats,
/// in order), the key, the range and the part ends inside it (where the
/// fills go).
#[derive(Clone, Copy)]
pub struct Input<'a> {
    pub hits: &'a [Hit],
    pub chords: &'a [Chord],
    pub key: Key,
    pub span: (f64, f64),
    pub ends: &'a [f64],
    pub tm: &'a TempoMap,
}

/// An articulation of a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Art {
    Plain,
    Palm,
    Slide,
    Legato,
    Dead,
    SlideOut,
    Harmonic,
}

/// A note being made (beats; `key` may still be outside the range).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ev {
    at: f64,
    len: f64,
    key: i32,
    vel: f32,
    art: Art,
}

// ------------------------------------------------------------- the line

/// A small deterministic hash in -1..1 (humanize, the melodic choices).
fn rnd(seed: u32, i: u32, salt: u32) -> f64 {
    let mut h = seed
        .wrapping_mul(0x9e37_79b9)
        .wrapping_add(i.wrapping_mul(0x85eb_ca6b))
        ^ salt.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    (h as f64 / u32::MAX as f64) * 2.0 - 1.0
}

/// The key of pitch class `pc` in octave `up` over the lowest key `lo`.
fn place(pc: u8, up: i32, lo: u8) -> i32 {
    lo as i32 + (pc as i32 - lo as i32).rem_euclid(12) + 12 * up
}

/// A key moved by octaves into `lo..=hi`.
fn fold(k: i32, lo: u8, hi: u8) -> i32 {
    let (lo, hi) = (lo as i32, hi as i32);
    let mut k = k;
    while k < lo {
        k += 12;
    }
    while k > hi && k - 12 >= lo {
        k -= 12;
    }
    k
}

/// The chord at `beat` (None: nothing sounds there).
fn chord_at(ch: &[Chord], beat: f64) -> Option<&Chord> {
    let i = ch.partition_point(|c| c.start <= beat + EPS);
    let c = ch.get(i.checked_sub(1)?)?;
    (beat < c.end - EPS).then_some(c)
}

/// STRICT on the chords: changes shorter than a beat (at 0; none at 1)
/// and roots the detection is unsure of are taken into the chord before
/// (or the next when there is none), then neighbours with one root are
/// one chord.
pub fn smooth(ch: &[Chord], strict: f32) -> Vec<Chord> {
    let strict = strict.clamp(0.0, 1.0) as f64;
    let min_len = (1.0 - strict) * 1.0;
    let min_conf = (1.0 - strict as f32) * 0.3;
    let mut out: Vec<Chord> = Vec::with_capacity(ch.len());
    for c in ch {
        let weak = c.end - c.start < min_len - EPS || c.conf < min_conf;
        match out.last_mut() {
            Some(l) if weak && (c.start - l.end).abs() < 0.25 => l.end = c.end,
            Some(l) if l.root == c.root && (c.start - l.end).abs() < 0.25 => {
                l.end = c.end;
                l.conf = l.conf.max(c.conf);
            }
            _ => out.push(*c),
        }
    }
    // A weak first chord takes the next one's root.
    if out.len() >= 2 {
        let (a, b) = (out[0], out[1]);
        if (a.end - a.start < min_len - EPS || a.conf < min_conf) && (b.start - a.end).abs() < 0.25
        {
            out[1].start = a.start;
            out.remove(0);
        }
    }
    out
}

/// STRICT on the timing: each hit pulled toward the nearest sixteenth by
/// `1 - strict`.
fn timed(h: &[Hit], strict: f32) -> Vec<Hit> {
    let pull = 1.0 - strict.clamp(0.0, 1.0) as f64;
    h.iter()
        .map(|x| {
            let g = (x.beat * 4.0).round() / 4.0;
            Hit {
                beat: x.beat + (g - x.beat) * pull,
                ..*x
            }
        })
        .collect()
}

/// The velocity of a note on a hit: `base`, moved toward the hit's own
/// velocity as strictly as the line follows.
fn follow_vel(base: f32, hit: u8, strict: f32) -> f32 {
    base + (hit as f32 - base) * 0.5 * strict.clamp(0.0, 1.0)
}

/// Whether `beat` is on a count (a beat of the bar).
fn on_count(tm: &TempoMap, beat: f64) -> bool {
    let (_, _, f) = tm.bar_of(beat + 1e-6);
    f < 1e-3 || f > 1.0 - 1e-3
}

/// Whether `beat` is on a bar line.
fn on_bar(tm: &TempoMap, beat: f64) -> bool {
    let b = tm.bar_start(tm.bar_of(beat + 1e-6).0);
    (b - beat).abs() < 1e-4
}

/// The hits DENSITY keeps (styles playing on hits): below 50 % the
/// quieter ones go (at 0 % only loud hits on a count).
fn thin(h: &[Hit], density: f32, tm: &TempoMap) -> Vec<Hit> {
    let d = density.clamp(0.0, 1.0);
    if d >= 0.5 || h.is_empty() {
        return h.to_vec();
    }
    let top = h.iter().map(|x| x.vel).max().unwrap_or(127) as f32;
    let th = top * (0.5 - d) * 1.2;
    h.iter()
        .filter(|x| x.vel as f32 >= th && (d >= 0.2 || on_count(tm, x.beat)))
        .copied()
        .collect()
}

/// The fifth above `root` in the key (the diminished one where the
/// perfect fifth is not in it).
fn fifth(root: i32, key: &Key) -> i32 {
    let pc = |k: i32| k.rem_euclid(12) as u8;
    if !key.has(pc(root + 7)) && key.has(pc(root + 6)) && key.has(pc(root)) {
        root + 6
    } else {
        root + 7
    }
}

/// The chord tones and in-key passing notes near `root` for the melodic
/// styles: the third (from the quality or the key), the fifth, the
/// octave.
fn third(root: i32, q: Quality, key: &Key) -> i32 {
    match q {
        Quality::Major => root + 4,
        Quality::Minor | Quality::Dim => root + 3,
        Quality::Power => {
            if key.has((root + 4).rem_euclid(12) as u8) && !key.has((root + 3).rem_euclid(12) as u8)
            {
                root + 4
            } else {
                root + 3
            }
        }
    }
}

/// The scale tone next to `k` toward `dir` (+1 up, -1 down).
fn scale_step(k: i32, dir: i32, key: &Key) -> i32 {
    let mut x = k + dir;
    for _ in 0..3 {
        if key.has(x.rem_euclid(12) as u8) {
            return x;
        }
        x += dir;
    }
    k + dir
}

/// The bass line (absolute beats; keyswitches included when on).
pub fn generate(inp: &Input, s: &Settings) -> Vec<Note> {
    let (lo, hi) = s.bass.range();
    let span = (inp.span.0.min(inp.span.1), inp.span.0.max(inp.span.1));
    if span.1 - span.0 < EPS {
        return Vec::new();
    }
    let chords: Vec<Chord> = smooth(inp.chords, s.strict)
        .into_iter()
        .filter(|c| c.end > span.0 + EPS && c.start < span.1 - EPS)
        .map(|c| Chord {
            start: c.start.max(span.0),
            end: c.end.min(span.1),
            ..c
        })
        .collect();
    let hits: Vec<Hit> = timed(inp.hits, s.strict)
        .into_iter()
        .filter(|h| h.beat >= span.0 - EPS && h.beat < span.1 - EPS)
        .collect();
    let octave = match s.octave {
        Octave::Auto => s.style.auto_octave(),
        o => o,
    };
    let up = octave.up();
    let root_key = |c: &Chord| place(c.root, up, lo);
    let g = Gen {
        tm: inp.tm,
        key: inp.key,
        chords: &chords,
        hits: &hits,
        s,
        span,
        ends: inp.ends,
    };
    let mut ev: Vec<Ev> = match s.style {
        Style::FollowKick => g.follow_kick(&root_key),
        Style::DoubleGuitar => g.double_guitar(&root_key),
        Style::DoomHold => g.doom_hold(&root_key),
        Style::EighthsDrive => g.eighths(&root_key),
        Style::RootFifth => g.root_fifth(&root_key),
        Style::PostRock => g.post_rock(&root_key),
        Style::Walking => g.walking(&root_key),
    };
    if octave == Octave::Pops {
        for e in ev.iter_mut() {
            if !on_count(inp.tm, e.at) && e.art != Art::Palm {
                e.key += 12;
            }
        }
    }
    if s.fills {
        g.fills(&mut ev, &root_key);
    }
    // Humanize: timing and velocity, a hash of the seed and the note.
    let h = s.humanize.clamp(0.0, 1.0) as f64;
    if h > 0.0 {
        for (i, e) in ev.iter_mut().enumerate() {
            let bpm = inp.tm.bpm_at(e.at);
            let dt = h * 0.012 * rnd(s.seed, i as u32, 1) * bpm / 60.0;
            let at = (e.at + dt).max(span.0);
            e.len = (e.len - (at - e.at)).max(0.03);
            e.at = at;
            e.vel += (h * 12.0 * rnd(s.seed, i as u32, 2)) as f32;
        }
    }
    tidy(&mut ev, span, lo, hi);
    emit(&ev, s.keyswitches)
}

/// The style players' shared state.
struct Gen<'a> {
    tm: &'a TempoMap,
    key: Key,
    chords: &'a [Chord],
    hits: &'a [Hit],
    s: &'a Settings,
    span: (f64, f64),
    ends: &'a [f64],
}

/// The gap before the next note (a fretting hand lifting): a 32nd.
const RELEASE: f64 = 0.125;

impl Gen<'_> {
    /// Notes on `hits`, each held until the next one or its chord ends.
    fn on_hits(&self, hits: &[Hit], root: &dyn Fn(&Chord) -> i32, base: f32) -> Vec<Ev> {
        let mut out = Vec::new();
        for (i, h) in hits.iter().enumerate() {
            let Some(c) = chord_at(self.chords, h.beat) else {
                continue;
            };
            let next = hits.get(i + 1).map(|n| n.beat).unwrap_or(self.span.1);
            let end = next.min(c.end).min(self.span.1);
            let mut len = (end - h.beat - RELEASE * 0.5).max(0.06);
            let art = if h.chug { Art::Palm } else { Art::Plain };
            if h.chug {
                len = len.min(0.5) * 0.85;
            }
            let accent = (h.beat - c.start).abs() < 0.05 || on_bar(self.tm, h.beat);
            let vel = if h.chug {
                follow_vel(arts::CHUG, h.vel, self.s.strict)
            } else if accent {
                follow_vel(arts::ACCENT, h.vel, self.s.strict)
            } else {
                follow_vel(base, h.vel, self.s.strict)
            };
            out.push(Ev {
                at: h.beat,
                len,
                key: root(c),
                vel,
                art,
            });
        }
        out
    }

    fn follow_kick(&self, root: &dyn Fn(&Chord) -> i32) -> Vec<Ev> {
        let d = self.s.density.clamp(0.0, 1.0);
        let hits = thin(self.hits, d, self.tm);
        let mut ev = self.on_hits(&hits, root, arts::PLAIN);
        // Above 50 %: long gaps between kicks get eighths on the root.
        if d > 0.5 {
            let gap = 4.0 - (d as f64 - 0.5) * 6.0; // 4 beats .. 1 beat
            let mut more = Vec::new();
            for w in ev.windows(2) {
                let (a, b) = (w[0], w[1]);
                if b.at - a.at > gap + EPS {
                    let mut t = (a.at * 2.0).floor() / 2.0 + 0.5;
                    while t < b.at - 0.25 {
                        if t > a.at + 0.25 {
                            if let Some(c) = chord_at(self.chords, t) {
                                more.push(Ev {
                                    at: t,
                                    len: 0.4,
                                    key: root(c),
                                    vel: arts::PASSING,
                                    art: Art::Plain,
                                });
                            }
                        }
                        t += 0.5;
                    }
                }
            }
            ev.extend(more);
        }
        ev
    }

    fn double_guitar(&self, root: &dyn Fn(&Chord) -> i32) -> Vec<Ev> {
        let d = self.s.density.clamp(0.0, 1.0);
        let hits: Vec<Hit> = self
            .hits
            .iter()
            .filter(|h| {
                if d >= 0.5 {
                    return true;
                }
                let e = (h.beat * 2.0 - (h.beat * 2.0).round()).abs() / 2.0;
                e < 1.0 / 24.0 && (d >= 0.2 || on_count(self.tm, h.beat))
            })
            .copied()
            .collect();
        self.on_hits(&hits, root, arts::PLAIN)
    }

    /// The note a chord starts with: on its first hit (a kick or a chord
    /// played within a sixteenth of it) when there is one.
    fn start_of(&self, c: &Chord) -> f64 {
        let i = self.hits.partition_point(|h| h.beat < c.start - 0.25);
        self.hits[i..]
            .iter()
            .take_while(|h| h.beat <= c.start + 0.25)
            .min_by(|a, b| {
                (a.beat - c.start)
                    .abs()
                    .total_cmp(&(b.beat - c.start).abs())
            })
            .map(|h| h.beat.max(c.start - 0.25).max(self.span.0))
            .unwrap_or(c.start)
    }

    fn doom_hold(&self, root: &dyn Fn(&Chord) -> i32) -> Vec<Ev> {
        let d = self.s.density.clamp(0.0, 1.0);
        let mut out: Vec<Ev> = Vec::new();
        for c in self.chords {
            let at = self.start_of(c);
            let k = root(c);
            // Slide into a change from a long note a fourth or less away.
            let art = match out.last() {
                Some(p)
                    if self.s.keyswitches
                        && p.len >= 2.0
                        && (k - p.key).abs() <= 5
                        && k != p.key
                        && (at - (p.at + p.len)).abs() < 0.5 =>
                {
                    Art::Slide
                }
                _ => Art::Plain,
            };
            // The ring: held to the chord's end, lifted a little before
            // the next note (a natural release).
            let mut strikes = vec![at];
            if d >= 1.0 / 3.0 {
                let step_half = d >= 2.0 / 3.0;
                let mut b = self.tm.next_bar_line(at + 1e-6);
                while b < c.end - 1.0 {
                    strikes.push(b);
                    if step_half {
                        let half = b + self.tm.bar_len(b) / 2.0;
                        if half < c.end - 1.0 {
                            strikes.push(half);
                        }
                    }
                    b = self.tm.next_bar_line(b + 1e-6);
                }
                strikes.sort_by(|a, b| a.total_cmp(b));
            }
            for (i, t) in strikes.iter().enumerate() {
                let end = strikes.get(i + 1).copied().unwrap_or(c.end);
                out.push(Ev {
                    at: *t,
                    len: (end - t - RELEASE).max(0.1),
                    key: k,
                    vel: if i == 0 { arts::HOLD } else { arts::RESTRIKE },
                    art: if i == 0 { art } else { Art::Plain },
                });
            }
        }
        out
    }

    /// The grid step DENSITY gives a pulse style: quarters, eighths or
    /// sixteenths.
    fn pulse(&self, quarters: f32, sixteenths: f32) -> f64 {
        let d = self.s.density.clamp(0.0, 1.0);
        if d < quarters {
            1.0
        } else if d > sixteenths {
            0.25
        } else {
            0.5
        }
    }

    /// The hit at `t` (within a 32nd), if any.
    fn hit_near(&self, t: f64) -> Option<&Hit> {
        let i = self.hits.partition_point(|h| h.beat < t - 0.125);
        self.hits[i..]
            .iter()
            .take_while(|h| h.beat <= t + 0.125)
            .next()
    }

    /// The grid positions of `step` inside `c` (its start first).
    fn grid_in(&self, c: &Chord, step: f64) -> Vec<f64> {
        let mut v = vec![self.start_of(c)];
        let mut t = (c.start / step).floor() * step + step;
        while t < c.end - step * 0.5 {
            if t > v[0] + step * 0.5 {
                v.push(t);
            }
            t += step;
        }
        v
    }

    fn eighths(&self, root: &dyn Fn(&Chord) -> i32) -> Vec<Ev> {
        let step = self.pulse(0.25, 0.75);
        let mut out = Vec::new();
        for c in self.chords {
            for t in self.grid_in(c, step) {
                let near = self.hit_near(t);
                let accent = near.is_some_and(|h| !h.chug) || on_bar(self.tm, t);
                let art = if near.is_some_and(|h| h.chug) {
                    Art::Palm
                } else {
                    Art::Plain
                };
                let base = if on_count(self.tm, t) {
                    arts::PLAIN + 6.0
                } else {
                    arts::PLAIN - 4.0
                };
                out.push(Ev {
                    at: t,
                    len: step * 0.85,
                    key: root(c),
                    vel: if accent { arts::ACCENT } else { base },
                    art,
                });
            }
        }
        out
    }

    fn root_fifth(&self, root: &dyn Fn(&Chord) -> i32) -> Vec<Ev> {
        let d = self.s.density.clamp(0.0, 1.0);
        let mut ev = if self.hits.is_empty() {
            // Without a rhythm source: quarters (eighths above 60 %).
            let step = if d > 0.6 { 0.5 } else { 1.0 };
            let mut v = Vec::new();
            for c in self.chords {
                for t in self.grid_in(c, step) {
                    v.push(Ev {
                        at: t,
                        len: step - RELEASE * 0.5,
                        key: root(c),
                        vel: arts::PLAIN,
                        art: Art::Plain,
                    });
                }
            }
            v
        } else {
            self.on_hits(&thin(self.hits, d, self.tm), root, arts::PLAIN)
        };
        // Root on the chord's first note and on the bar's first and
        // middle counts; the fifth between (more of them with DENSITY).
        let mut first_of: Option<f64> = None;
        for e in ev.iter_mut() {
            let Some(c) = chord_at(self.chords, e.at + 1e-6) else {
                continue;
            };
            if first_of != Some(c.start) {
                first_of = Some(c.start);
                continue;
            }
            let (_, count, f) = self.tm.bar_of(e.at + 1e-6);
            let num = self.tm.meter_at(e.at).0.max(1);
            let strong = (f < 1e-3 || f > 1.0 - 1e-3) && (count == 0 || count * 2 == num);
            if strong {
                continue;
            }
            let k = root(c);
            let off = !(f < 1e-3 || f > 1.0 - 1e-3);
            if off && d < 0.5 {
                continue;
            }
            let x = fifth(k, &self.key);
            e.key = if d > 0.8 && off { k + 12 } else { x };
            e.vel = e.vel.min(arts::PLAIN);
        }
        ev.sort_by(|a, b| a.at.total_cmp(&b.at));
        ev
    }

    fn post_rock(&self, root: &dyn Fn(&Chord) -> i32) -> Vec<Ev> {
        let step = self.pulse(0.33, 0.85);
        let mut out: Vec<Ev> = Vec::new();
        for (ci, c) in self.chords.iter().enumerate() {
            let k = root(c);
            let next = self
                .chords
                .get(ci + 1)
                .filter(|n| (n.start - c.end).abs() < 0.25)
                .map(root);
            let ts = self.grid_in(c, step);
            let n = ts.len();
            // The tones the line leans on: root, third, fifth, octave.
            let tones = [
                k,
                third(k, c.quality, &self.key),
                fifth(k, &self.key),
                k + 12,
            ];
            let mut cur = k;
            for (i, t) in ts.iter().enumerate() {
                let left = n - i;
                let key = if i == 0 {
                    k
                } else if let (Some(nk), true) = (next, left <= 2) {
                    // Into the next root: scale steps toward it.
                    let dir = if nk > cur { 1 } else { -1 };
                    if left == 1 && (nk - cur).abs() > 2 {
                        scale_step(nk, -dir, &self.key)
                    } else {
                        scale_step(cur, dir, &self.key)
                    }
                } else {
                    let r = rnd(self.s.seed, ci as u32 * 64 + i as u32, 7);
                    let pick = ((r + 1.0) * 2.0).floor().clamp(0.0, 3.0) as usize;
                    let mut x = tones[pick];
                    // A passing tone now and then between two tones.
                    if r.abs() < 0.2 && (x - cur).abs() > 2 {
                        x = scale_step(cur, if x > cur { 1 } else { -1 }, &self.key);
                    }
                    x
                };
                cur = key;
                let art = if i == 0
                    && self.s.keyswitches
                    && out
                        .last()
                        .is_some_and(|p| (p.key - key).abs() <= 5 && p.key != key && p.len >= 1.0)
                {
                    Art::Slide
                } else {
                    Art::Plain
                };
                let end = ts.get(i + 1).copied().unwrap_or(c.end);
                out.push(Ev {
                    at: *t,
                    len: (end - t - RELEASE * 0.4).max(0.1),
                    key,
                    vel: if i == 0 {
                        arts::ACCENT - 6.0
                    } else if on_count(self.tm, *t) {
                        arts::PLAIN
                    } else {
                        arts::PASSING
                    },
                    art,
                });
            }
        }
        out
    }

    fn walking(&self, root: &dyn Fn(&Chord) -> i32) -> Vec<Ev> {
        let mut out: Vec<Ev> = Vec::new();
        let mut cur: Option<i32> = None;
        let mut t = self.span.0.ceil().max(self.span.0);
        let mut i = 0u32;
        while t < self.span.1 - 0.5 {
            let step = self.tm.count_len(t).max(0.25);
            let Some(c) = chord_at(self.chords, t + 1e-6) else {
                t += step;
                cur = None;
                continue;
            };
            let k = root(c);
            let next_t = t + step;
            let change = next_t >= c.end - 1e-6;
            let nk = chord_at(self.chords, c.end + 1e-6)
                .filter(|_| change && c.end < self.span.1 - EPS)
                .map(root);
            let key = if (t - c.start).abs() < 1e-6 || on_bar(self.tm, t) || cur.is_none() {
                k
            } else if let Some(nk) = nk {
                // The approach: a half step below or above the next root.
                let p = cur.unwrap_or(k);
                let approach = if p <= nk { nk - 1 } else { nk + 1 };
                if rnd(self.s.seed, i, 3) > 0.3 {
                    approach
                } else {
                    scale_step(nk, if p <= nk { -1 } else { 1 }, &self.key)
                }
            } else {
                let p = cur.unwrap_or(k);
                let cands = [
                    third(k, c.quality, &self.key),
                    fifth(k, &self.key),
                    k + 12,
                    scale_step(p, 1, &self.key),
                    scale_step(p, -1, &self.key),
                    fifth(k, &self.key) - 12,
                ];
                // The nearest that moves (a walk does not stand still).
                let pick = (rnd(self.s.seed, i, 5).abs() * 2.0) as usize;
                let mut v: Vec<i32> = cands.iter().copied().filter(|x| *x != p).collect();
                v.sort_by_key(|x| (x - p).abs());
                v.get(pick.min(v.len().saturating_sub(1)))
                    .copied()
                    .unwrap_or(k)
            };
            cur = Some(key);
            out.push(Ev {
                at: t,
                len: step - RELEASE * 0.4,
                key,
                vel: if on_bar(self.tm, t) {
                    arts::PLAIN + 8.0
                } else {
                    arts::PLAIN - 2.0
                },
                art: Art::Plain,
            });
            i += 1;
            t = next_t;
        }
        out
    }

    /// FILLS: the last beat (two above 50 % density) before each part
    /// end inside the range runs into the next part's root; the note
    /// there slides in (keyswitches on).
    fn fills(&self, ev: &mut Vec<Ev>, root: &dyn Fn(&Chord) -> i32) {
        let d = self.s.density.clamp(0.0, 1.0);
        let len = if d > 0.5 { 2.0 } else { 1.0 };
        let step = match self.s.style {
            Style::DoomHold | Style::PostRock | Style::Walking => 0.5,
            _ => 0.25,
        };
        for e in self.span_ends() {
            let a = e - len;
            if a < self.span.0 + 1.0 {
                continue;
            }
            let (Some(from), Some(to)) = (
                chord_at(self.chords, a + 1e-6),
                chord_at(self.chords, e + 1e-6),
            ) else {
                continue;
            };
            let (fk, tk) = (root(from), root(to));
            // Clear the fill's room (a note ringing into it ends there).
            ev.retain(|x| x.at < a - EPS || x.at >= e - EPS);
            for x in ev.iter_mut() {
                if x.at < a && x.at + x.len > a {
                    x.len = (a - x.at - 0.03).max(0.05);
                }
            }
            let n = (len / step).round() as usize;
            // Walk from the old root toward the new one in the key,
            // ending a scale step from it (it resolves on the change).
            let dir = if tk >= fk { 1 } else { -1 };
            let mut notes = Vec::with_capacity(n);
            let mut k = scale_step(tk, -dir, &self.key);
            for _ in 0..n {
                notes.push(k);
                k = scale_step(k, -dir, &self.key);
            }
            notes.reverse();
            if notes.first().is_some_and(|f| (f - fk).abs() > 7) {
                // Too far: start from the old root instead.
                notes[0] = fk;
            }
            for (i, k) in notes.iter().enumerate() {
                let t = a + i as f64 * step;
                let f = if n > 1 {
                    i as f32 / (n - 1) as f32
                } else {
                    1.0
                };
                ev.push(Ev {
                    at: t,
                    len: step * 0.9,
                    key: *k,
                    vel: arts::FILL_FROM + (arts::FILL_TO - arts::FILL_FROM) * f,
                    art: Art::Plain,
                });
            }
            if self.s.keyswitches {
                if let Some(x) = ev
                    .iter_mut()
                    .find(|x| (x.at - e).abs() < 0.13 && x.art == Art::Plain)
                {
                    x.art = Art::Slide;
                }
            }
        }
        ev.sort_by(|a, b| a.at.total_cmp(&b.at));
    }

    /// The part ends inside the range (not its end).
    fn span_ends(&self) -> Vec<f64> {
        let mut v: Vec<f64> = self
            .ends
            .iter()
            .copied()
            .filter(|e| *e > self.span.0 + EPS && *e < self.span.1 - 0.5)
            .collect();
        v.sort_by(|a, b| a.total_cmp(b));
        v.dedup_by(|b, a| (*b - *a).abs() < 0.5);
        v
    }
}

/// Tidy the line: in time order, inside the range, every note in the
/// bass's range (octaves), one note at a time (each ends before the next
/// starts; one it slides or hammers into is held a 32nd into it),
/// velocities 1..127.
fn tidy(ev: &mut Vec<Ev>, span: (f64, f64), lo: u8, hi: u8) {
    ev.retain(|e| e.at >= span.0 - EPS && e.at < span.1 - 0.02);
    ev.sort_by(|a, b| a.at.total_cmp(&b.at));
    ev.dedup_by(|b, a| (b.at - a.at).abs() < 0.02);
    for e in ev.iter_mut() {
        e.key = fold(e.key, lo, hi);
        e.vel = e.vel.clamp(1.0, 127.0);
    }
    let n = ev.len();
    for i in 0..n {
        let next = if i + 1 < n { ev[i + 1].at } else { span.1 };
        let legato = i + 1 < n && matches!(ev[i + 1].art, Art::Slide | Art::Legato);
        let room = next - ev[i].at - 0.02;
        ev[i].len = ev[i].len.min(room).min(span.1 - ev[i].at).max(0.02);
        if legato {
            // Held a 32nd into the next note: NIRUBASS slides or hammers
            // from the note still held.
            ev[i].len = (next - ev[i].at + arts::HOLD_INTO).max(0.02);
        }
    }
}

/// The notes (keyswitches with them when on).
fn emit(ev: &[Ev], ks: bool) -> Vec<Note> {
    let mut out = Vec::with_capacity(ev.len() * 2);
    for e in ev {
        let key = e.key.clamp(0, 127) as u8;
        if let Some(k) = arts::key(e.art).filter(|_| ks) {
            // The same start and length as its note.
            out.push(Note(e.at, e.len, k, arts::VELOCITY, 0));
        }
        out.push(Note(e.at, e.len, key, e.vel.round() as u8, 0));
    }
    out
}

/// The played notes of a line (keyswitches left out).
pub fn played(notes: &[Note]) -> impl Iterator<Item = &Note> {
    notes.iter().filter(|n| n.key() < arts::LOWEST)
}

#[cfg(test)]
pub(crate) mod tests;
