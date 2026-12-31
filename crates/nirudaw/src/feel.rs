//! FEEL (1.16): a band's performance feel on MIDI tracks, without
//! moving a single stored note (docs/NIRUDAW-DESIGN.md, section 34).
//!
//! FEEL is off by default. The FEEL chooser lists the MIDI tracks with a
//! suggested role (`suggest_role`), all unticked; the ticked tracks join
//! the band (`TrackX::feel`) and `Project::feel` holds the style, Amount,
//! Energy, the "More" controls and the seed.
//!
//! Everything here is a pure function of the project: `project_map`
//! gives, for every clip of every track in the band, the take as it is
//! played (loops and comps written out) with the feel applied, in beats.
//! The engine compiles that take instead of the stored one, so the feel
//! is applied once at the source, before the instrument: NIRUSAMPLE,
//! NIRUBASS, any other instrument and MIDI out get the same notes, layered
//! instruments stay in phase, live input and monitoring never pass
//! through it, the audio thread does nothing new, and an export plays
//! exactly what playback plays. BAKE writes the same take into the clip
//! (`bake`), so a baked clip renders sample for sample as it played.
//!
//! The models (all deterministic from the seed, nothing is white noise
//! on its own):
//! - accents by place in the bar (downbeat, backbeat, offbeats, 16ths);
//! - a band stream: slow smooth noise every track of the band shares, so
//!   the band leans together; each track adds its own smooth drift;
//! - dynamics that follow note density: fast notes are lower and more
//!   even, slow notes get the wide range;
//! - fatigue in long fast runs (blasts, double kick): velocity sinks and
//!   timing wobbles more, and recovers in the breaks;
//! - limbs: the left foot is weaker in double kick runs, hands alternate
//!   in rolls and blasts, the hat is lighter on the backbeat;
//! - ghost notes stay soft, fills rise, crashes at part starts speak;
//! - timing is a fraction of the local note step, never fixed ms;
//! - bass locks to the kick or lays back, with its own length feel;
//! - keys: chord spread, top voice, a softer and later left hand,
//!   lengths, rubato (pads breathe slower and vary less);
//! - optional tempo breathing in the band stream (the click follows it).
use crate::model::{Clip, ClipData, MidiTake, Note, Project, Track, TrackKind, NOTE_PIN};
use crate::tempo::TempoMap;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// What a track plays in the band.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    #[default]
    Kick,
    Snare,
    Hihat,
    Ride,
    Toms,
    Cymbal,
    /// A whole kit on one track (NIRUDRUMS, a GM map): each note gets the
    /// role of its key.
    Kit,
    Bass,
    Keys,
    /// Pads and synths: keys that breathe slower and vary less.
    Pad,
}

pub const ROLES: [Role; 10] = [
    Role::Kick,
    Role::Snare,
    Role::Hihat,
    Role::Ride,
    Role::Toms,
    Role::Cymbal,
    Role::Kit,
    Role::Bass,
    Role::Keys,
    Role::Pad,
];

impl Role {
    /// The chip's short name ("HH 70%").
    pub fn short(self) -> &'static str {
        match self {
            Role::Kick => "KK",
            Role::Snare => "SN",
            Role::Hihat => "HH",
            Role::Ride => "RD",
            Role::Toms => "TM",
            Role::Cymbal => "CY",
            Role::Kit => "KIT",
            Role::Bass => "BS",
            Role::Keys => "KEY",
            Role::Pad => "PAD",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Role::Kick => "KICK",
            Role::Snare => "SNARE",
            Role::Hihat => "HI-HAT",
            Role::Ride => "RIDE",
            Role::Toms => "TOMS",
            Role::Cymbal => "CYMBALS",
            Role::Kit => "DRUM KIT",
            Role::Bass => "BASS",
            Role::Keys => "KEYS",
            Role::Pad => "PAD / SYNTH",
        }
    }
    pub fn is_drum(self) -> bool {
        !matches!(self, Role::Bass | Role::Keys | Role::Pad)
    }
    pub fn next(self, back: bool) -> Role {
        let i = ROLES.iter().position(|r| *r == self).unwrap_or(0);
        let n = ROLES.len();
        ROLES[if back { (i + n - 1) % n } else { (i + 1) % n }]
    }
    /// The role of a GM drum key on a kit track.
    pub fn of_gm_key(key: u8) -> Role {
        match key {
            35 | 36 => Role::Kick,
            37..=40 => Role::Snare,
            42 | 44 | 46 | 21..=23 => Role::Hihat,
            51 | 53 | 59 => Role::Ride,
            41 | 43 | 45 | 47 | 48 | 50 => Role::Toms,
            49 | 52 | 55 | 57 => Role::Cymbal,
            _ => Role::Hihat,
        }
    }
}

/// The styles. FEEL is for music that should live: doom, black, death,
/// ambient (Rock 8 and 16 are extras).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    #[default]
    Doom,
    FuneralDoom,
    BlackRaw,
    BlackAtmospheric,
    DeathOldSchool,
    DeathTight,
    AmbientRitual,
    Rock8,
    Rock16,
}

pub const STYLES: [Style; 9] = [
    Style::Doom,
    Style::FuneralDoom,
    Style::BlackRaw,
    Style::BlackAtmospheric,
    Style::DeathOldSchool,
    Style::DeathTight,
    Style::AmbientRitual,
    Style::Rock8,
    Style::Rock16,
];

/// A style's model depths, as they are at the style's own default
/// amount. Timing values are beats or fractions of the local note step.
#[derive(Clone, Copy, Debug)]
pub struct StyleP {
    /// Per-note timing (fraction of the local note step).
    pub timing: f32,
    /// Band drift (beats) and its rate (knots per beat).
    pub drift: f32,
    pub rate: f64,
    /// Accent depth by place in the bar (velocity fraction).
    pub accent: f32,
    /// Velocity range of slow notes (fraction).
    pub vrange: f32,
    /// How much lower the fastest notes are (fraction).
    pub fast_drop: f32,
    /// Fatigue strength (0 none).
    pub fatigue: f32,
    /// Length variation (fraction).
    pub length: f32,
    /// Bass on the kick (1 locked, 0 its own).
    pub lock: f32,
    /// Bass lay back (beats).
    pub lay: f32,
    /// Keys rubato (beats).
    pub rubato: f32,
    /// Tempo breathing depth (beats, when it is on).
    pub breathe: f32,
    /// Rush at full Energy (beats earlier).
    pub rush: f32,
    /// Where the hat and the snare sit (beats, later is plus).
    pub hat: f32,
    pub snare: f32,
    /// Chord spread (beats from the lowest to the highest note).
    pub spread: f32,
    /// The default amount (0..1).
    pub amount: f32,
}

impl Style {
    pub fn name(self) -> &'static str {
        match self {
            Style::Doom => "DOOM",
            Style::FuneralDoom => "FUNERAL DOOM",
            Style::BlackRaw => "BLACK RAW",
            Style::BlackAtmospheric => "BLACK ATMOSPHERIC",
            Style::DeathOldSchool => "DEATH OLD SCHOOL",
            Style::DeathTight => "DEATH TIGHT",
            Style::AmbientRitual => "AMBIENT / RITUAL",
            Style::Rock8 => "ROCK 8",
            Style::Rock16 => "ROCK 16",
        }
    }
    pub fn next(self, back: bool) -> Style {
        let i = STYLES.iter().position(|s| *s == self).unwrap_or(0);
        let n = STYLES.len();
        STYLES[if back { (i + n - 1) % n } else { (i + 1) % n }]
    }
    pub fn p(self) -> StyleP {
        let b = StyleP {
            timing: 0.10,
            drift: 0.015,
            rate: 0.5,
            accent: 0.20,
            vrange: 0.12,
            fast_drop: 0.12,
            fatigue: 0.6,
            length: 0.08,
            lock: 0.8,
            lay: 0.0,
            rubato: 0.01,
            breathe: 0.02,
            rush: 0.004,
            hat: 0.0,
            snare: 0.004,
            spread: 0.008,
            amount: 0.5,
        };
        match self {
            Style::Doom => StyleP {
                timing: 0.10,
                drift: 0.020,
                rate: 0.25,
                accent: 0.22,
                vrange: 0.16,
                fast_drop: 0.10,
                fatigue: 0.5,
                length: 0.10,
                lock: 0.5,
                lay: 0.018,
                rubato: 0.02,
                breathe: 0.04,
                rush: -0.004,
                hat: 0.004,
                snare: 0.012,
                spread: 0.010,
                amount: 0.6,
            },
            Style::FuneralDoom => StyleP {
                timing: 0.08,
                drift: 0.025,
                rate: 0.125,
                accent: 0.25,
                vrange: 0.20,
                fast_drop: 0.08,
                fatigue: 0.3,
                length: 0.12,
                lock: 0.3,
                lay: 0.025,
                rubato: 0.035,
                breathe: 0.06,
                rush: -0.006,
                hat: 0.006,
                snare: 0.018,
                spread: 0.014,
                amount: 0.55,
            },
            Style::BlackRaw => StyleP {
                timing: 0.16,
                drift: 0.015,
                rate: 0.5,
                accent: 0.12,
                vrange: 0.10,
                fast_drop: 0.18,
                fatigue: 1.0,
                length: 0.06,
                lock: 0.8,
                lay: 0.0,
                rubato: 0.005,
                breathe: 0.02,
                rush: 0.010,
                hat: -0.004,
                snare: 0.0,
                spread: 0.004,
                amount: 0.5,
            },
            Style::BlackAtmospheric => StyleP {
                timing: 0.12,
                drift: 0.018,
                rate: 0.33,
                accent: 0.16,
                vrange: 0.12,
                fast_drop: 0.14,
                fatigue: 0.8,
                length: 0.10,
                lock: 0.7,
                lay: 0.004,
                rubato: 0.02,
                breathe: 0.03,
                rush: 0.006,
                hat: -0.002,
                snare: 0.004,
                spread: 0.010,
                amount: 0.55,
            },
            Style::DeathOldSchool => StyleP {
                timing: 0.12,
                drift: 0.012,
                rush: 0.008,
                fatigue: 0.9,
                fast_drop: 0.14,
                lock: 0.9,
                snare: 0.002,
                spread: 0.004,
                rubato: 0.005,
                ..b
            },
            Style::DeathTight => StyleP {
                timing: 0.05,
                drift: 0.005,
                accent: 0.14,
                vrange: 0.06,
                fast_drop: 0.10,
                length: 0.03,
                lock: 1.0,
                rubato: 0.0,
                breathe: 0.01,
                snare: 0.0,
                spread: 0.002,
                amount: 0.25,
                ..b
            },
            Style::AmbientRitual => StyleP {
                timing: 0.10,
                drift: 0.03,
                rate: 0.125,
                accent: 0.14,
                vrange: 0.22,
                fast_drop: 0.05,
                fatigue: 0.2,
                length: 0.18,
                lock: 0.3,
                lay: 0.01,
                rubato: 0.06,
                breathe: 0.06,
                rush: 0.0,
                hat: 0.004,
                snare: 0.01,
                spread: 0.02,
                amount: 0.7,
            },
            Style::Rock8 => StyleP {
                timing: 0.08,
                accent: 0.25,
                fatigue: 0.3,
                lay: 0.004,
                snare: 0.006,
                ..b
            },
            Style::Rock16 => StyleP {
                timing: 0.08,
                accent: 0.22,
                fatigue: 0.3,
                lay: 0.004,
                hat: -0.002,
                snare: 0.006,
                ..b
            },
        }
    }
}

fn one() -> f32 {
    1.0
}
fn half() -> f32 {
    0.5
}
fn is_false(v: &bool) -> bool {
    !*v
}
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}
fn is_one(v: &f32) -> bool {
    *v == 1.0
}

/// The "More" controls: multipliers of the style (1 = as the style has
/// it) and the push (-1 earlier .. 1 laid back, 0 = the style's).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct More {
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub accent: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub push: f32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub drift: f32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub length: f32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub spread: f32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub top: f32,
}

impl Default for More {
    fn default() -> Self {
        More {
            accent: 1.0,
            push: 0.0,
            drift: 1.0,
            length: 1.0,
            spread: 1.0,
            top: 1.0,
        }
    }
}

/// The "More" controls by index (the panel's rows): name, range.
pub const MORE: [(&str, f32, f32); 6] = [
    ("ACCENT", 0.0, 2.0),
    ("PUSH / LAY BACK", -1.0, 1.0),
    ("DRIFT", 0.0, 2.0),
    ("LENGTH", 0.0, 2.0),
    ("KEYS SPREAD", 0.0, 2.0),
    ("TOP VOICE", 0.0, 2.0),
];

impl More {
    pub fn get(&self, i: usize) -> f32 {
        [
            self.accent,
            self.push,
            self.drift,
            self.length,
            self.spread,
            self.top,
        ][i.min(5)]
    }
    pub fn set(&mut self, i: usize, v: f32) {
        let (_, lo, hi) = MORE[i.min(5)];
        let v = v.clamp(lo, hi);
        match i {
            0 => self.accent = v,
            1 => self.push = v,
            2 => self.drift = v,
            3 => self.length = v,
            4 => self.spread = v,
            _ => self.top = v,
        }
    }
}

/// The project's FEEL (`Project::feel`; None: never used, off).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Feel {
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub style: Style,
    /// 0..1; the style's default amount plays the style as it is.
    #[serde(default = "half")]
    pub amount: f32,
    /// 0..1 (0.5 neutral): softer and laid back to harder and rushing.
    #[serde(default = "half")]
    pub energy: f32,
    /// Energy by part (part id, 0..1): it follows the arrangement.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub part_energy: Vec<(u32, f32)>,
    /// An Energy curve (beat, 0..1), joined by straight lines; wins over
    /// the parts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub energy_points: Vec<(f64, f32)>,
    /// The take's seed (NEW TAKE changes it).
    #[serde(default)]
    pub seed: u32,
    #[serde(default)]
    pub more: More,
    /// Tempo breathing in the band stream (off by default; the click
    /// follows it).
    #[serde(default, skip_serializing_if = "is_false")]
    pub breathe: bool,
    /// LOCK FEEL: nothing that changes the sound may change.
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
}

impl Default for Feel {
    fn default() -> Self {
        let style = Style::Doom;
        Feel {
            on: false,
            style,
            amount: style.p().amount,
            energy: 0.5,
            part_energy: Vec::new(),
            energy_points: Vec::new(),
            seed: 1,
            more: More::default(),
            breathe: false,
            locked: false,
        }
    }
}

impl Feel {
    /// Pick a style (the amount goes to the style's default).
    pub fn with_style(mut self, s: Style) -> Feel {
        self.style = s;
        self.amount = s.p().amount;
        self
    }
    /// NEW TAKE: another seed, the same settings.
    pub fn new_take(&mut self) {
        self.seed = (mix(u64::from(self.seed) + 0x9e37) as u32) | 1;
    }
    /// Whether `b` sounds the same as `self` (what LOCK FEEL guards).
    pub fn same_sound(&self, b: &Feel) -> bool {
        let mut x = b.clone();
        x.locked = self.locked;
        x.on = self.on;
        *self == x && self.on == b.on
    }
    /// The Energy at `beat`.
    pub fn energy_at(&self, p: &Project, beat: f64) -> f32 {
        let e = &self.energy_points;
        if !e.is_empty() {
            if beat <= e[0].0 {
                return e[0].1;
            }
            let i = e.partition_point(|q| q.0 <= beat);
            if i >= e.len() {
                return e[e.len() - 1].1;
            }
            let (a, b) = (e[i - 1], e[i]);
            let t = ((beat - a.0) / (b.0 - a.0).max(1e-9)) as f32;
            return (a.1 + (b.1 - a.1) * t).clamp(0.0, 1.0);
        }
        if !self.part_energy.is_empty() {
            if let Some(q) = p.parts.iter().find(|q| beat >= q.start && beat < q.end) {
                if let Some(v) = self.part_energy.iter().find(|v| v.0 == q.id) {
                    return v.1.clamp(0.0, 1.0);
                }
            }
        }
        self.energy.clamp(0.0, 1.0)
    }
}

/// A track in the band (`TrackX::feel`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackFeel {
    pub role: Role,
    /// 0..1.5 (1: the band's amount).
    #[serde(default = "one")]
    pub amount: f32,
    /// Off keeps the role and the amount (the chip's OFF).
    #[serde(default = "yes")]
    pub on: bool,
}

fn yes() -> bool {
    true
}

impl TrackFeel {
    pub fn new(role: Role) -> TrackFeel {
        TrackFeel {
            role,
            amount: 1.0,
            on: true,
        }
    }
    /// "HH 70%" (or "HH OFF").
    pub fn chip(&self) -> String {
        if self.on {
            format!("{} {:.0}%", self.role.short(), self.amount * 100.0)
        } else {
            format!("{} OFF", self.role.short())
        }
    }
}

// ----------------------------------------------------------- roles

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn role_of_name(name: &str) -> Option<Role> {
    // 1.16 drumlayers: a drum piece's name (`KICK_BlackEarth`, `HAT
    // HALFCLOSED`, `CYM TRASHCHINA20`): its group says the role.
    if let Some(r) = crate::drumkit::totracks::role_of_piece(&name.replace(' ', "_")) {
        return Some(r);
    }
    let ws = words(name);
    let has = |k: &[&str]| ws.iter().any(|w| k.contains(&w.as_str()));
    // Names that read as a kit first ("drums", "kit").
    if has(&["drums", "kit", "drumkit", "gm"]) && !has(&["kick", "snare", "hat", "hihat"]) {
        return Some(Role::Kit);
    }
    if has(&["bd", "kik"]) {
        return Some(Role::Kick);
    }
    if has(&["sn", "sd"]) {
        return Some(Role::Snare);
    }
    if has(&["hh", "hat", "hats"]) {
        return Some(Role::Hihat);
    }
    if has(&["bass", "sub", "nirubass"]) && !has(&["drum", "kick", "bd"]) {
        return Some(Role::Bass);
    }
    if let Some(g) = crate::drumkit::guess(name) {
        return Some(match g {
            crate::drumkit::Guess::Tom(_) => Role::Toms,
            crate::drumkit::Guess::Key(k, _) => Role::of_gm_key(k),
        });
    }
    if has(&[
        "piano",
        "keys",
        "key",
        "rhodes",
        "epiano",
        "ep",
        "organ",
        "wurli",
        "clav",
        "lead",
        "nirukeys",
        "mellotron",
    ]) {
        return Some(Role::Keys);
    }
    if has(&[
        "pad", "pads", "synth", "drone", "strings", "string", "choir", "juno", "atmos", "ambient",
        "texture", "mortis", "vesper", "cinder", "liturgia",
    ]) {
        return Some(Role::Pad);
    }
    None
}

/// The role FEEL suggests for a track (from its name, its NIRUSAMPLE
/// sample or pack, its instrument); None for tracks without MIDI.
pub fn suggest_role(t: &Track) -> Option<Role> {
    if t.kind != TrackKind::Instrument {
        return None;
    }
    let plugin = t
        .instrument
        .as_ref()
        .map(|s| s.plugin.as_str())
        .unwrap_or("");
    if plugin == "nirudrums" {
        return Some(Role::Kit);
    }
    if plugin == "nirubass" {
        return Some(Role::Bass);
    }
    if let Some(r) = role_of_name(&t.name) {
        return Some(r);
    }
    if let Some(s) = t.instrument.as_ref() {
        // 1.16 drumlayers: a drum piece of a layered pack (`HAT`,
        // `SNARE_NorthernVoid_CAVERN`, `sfz:FROST.sfz:42,46`).
        if let Some(piece) =
            crate::drumkit::string_slot(&s.state, "piece").filter(|x| !x.is_empty())
        {
            if let Some(r) = piece_role(&piece) {
                return Some(r);
            }
        }
        for key in ["sample", "pack", "instrument", "multi"] {
            if let Some(v) = crate::drumkit::string_slot(&s.state, key) {
                let stem = std::path::Path::new(&v)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or(v.clone());
                // NIRU-DS-<KIT>_<PIECE> and NIRU-INST-<NAME>.
                if let Some(r) =
                    role_of_name(&stem.replace("NIRU-DS-", "").replace("NIRU-INST-", ""))
                {
                    return Some(r);
                }
                if let Some(r) = std::path::Path::new(&v)
                    .parent()
                    .and_then(|d| d.file_name())
                    .and_then(|d| role_of_name(&d.to_string_lossy()))
                {
                    return Some(r);
                }
            }
        }
    }
    match plugin {
        "nirukeys" => Some(Role::Keys),
        "nirusynth" | "nirudrone" | "nirusvartsynth" | "nirusoundscapes" => Some(Role::Pad),
        _ => Some(Role::Keys),
    }
}

/// The role of a NIRUSAMPLE drum piece by its id (an SFZ piece: by the
/// GM key it plays first).
fn piece_role(piece: &str) -> Option<Role> {
    if let Some(rest) = piece.strip_prefix("sfz:") {
        let keys = rest.rsplit_once(':').map(|x| x.1).unwrap_or("");
        let k = keys
            .split(',')
            .next()
            .and_then(|e| e.rsplit('>').next())
            .and_then(|k| k.trim().parse::<u8>().ok())?;
        return Some(Role::of_gm_key(k));
    }
    crate::drumkit::totracks::role_of_piece(piece)
}

/// The role of a note on a kit track: its drum grid row's name when it
/// reads as a piece (a layered kit's own keys: `SNARE NORTHERNVOID` on
/// 70), else its GM key.
pub fn kit_key_role(t: &Track, key: u8) -> Role {
    t.drum
        .names
        .get(&key)
        .and_then(|n| role_of_name(n))
        .filter(|r| r.is_drum() && *r != Role::Kit)
        .unwrap_or_else(|| Role::of_gm_key(key))
}

/// The role a track plays in the band now (None: not in it, or off).
pub fn track_role(t: &Track) -> Option<(Role, f32)> {
    let f = t.x.feel.as_ref().filter(|f| f.on)?;
    (t.kind == TrackKind::Instrument).then_some((f.role, f.amount.clamp(0.0, 1.5)))
}

// ----------------------------------------------------------- noise

#[inline]
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A value in -1..1 from the seed and two keys.
#[inline]
fn unit(seed: u32, a: u64, b: u64) -> f32 {
    let h = mix(u64::from(seed) ^ mix(a ^ mix(b)));
    ((h >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
}

/// Smooth (C1) value noise in -1..1 at `x`, two octaves.
pub fn smooth(seed: u32, stream: u64, x: f64) -> f32 {
    let one = |x: f64, s: u64| {
        let i = x.floor();
        let t = (x - i) as f32;
        let k = i as i64 as u64;
        let a = unit(seed, s, k);
        let b = unit(seed, s, k.wrapping_add(1));
        let w = t * t * (3.0 - 2.0 * t);
        a + (b - a) * w
    };
    (one(x, stream) * 0.72 + one(x * 2.31 + 17.0, stream ^ 0x5bd1) * 0.28).clamp(-1.0, 1.0)
}

const BAND: u64 = 0xBA4D;
/// How far before a loop's edge a moved note stays (beats).
const LOOP_GUARD: f64 = 1.0 / 960.0;
const BREATH: u64 = 0xB4EA;

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ----------------------------------------------------------- the map

/// What FEEL plays: the played take of every clip in the band, and the
/// tempo breathing (beat, offset in beats) the click follows (empty: no
/// breathing).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeelOut {
    pub clips: HashMap<u32, MidiTake>,
    pub warp: Vec<(f64, f64)>,
}

/// One note of a track's band stream.
#[derive(Clone, Copy, Debug)]
struct Ev {
    beat: f64,
    len: f64,
    key: u8,
    vel: u8,
    pin: bool,
    role: Role,
    /// Index into the track's clips and into that take's notes.
    clip: usize,
    idx: usize,
}

#[derive(Clone, Copy, Debug)]
struct Eff {
    beat: f64,
    len: f64,
    vel: u8,
}

struct Cx<'a> {
    p: &'a Project,
    f: &'a Feel,
    sp: StyleP,
    tm: TempoMap,
    seed: u32,
    /// The band's amount against the style's default.
    g: f32,
    part_starts: Vec<f64>,
}

impl Cx<'_> {
    fn band(&self, b: f64) -> f64 {
        f64::from(smooth(self.seed, BAND, b * self.sp.rate))
            * f64::from(self.sp.drift * self.f.more.drift * self.g)
    }
    fn breath(&self, b: f64) -> f64 {
        if !self.f.breathe {
            return 0.0;
        }
        f64::from(smooth(self.seed, BREATH, b / 8.0)) * f64::from(self.sp.breathe * self.g)
    }
    fn push(&self) -> f64 {
        f64::from(self.f.more.push) * 0.02
    }
    /// How strong a beat place is (1 the downbeat .. 0.15 a 16th).
    fn weight(&self, b: f64) -> (f32, bool) {
        let (_, c, frac) = self.tm.bar_of(b);
        let (num, _) = self.tm.meter_at(b);
        let near = |x: f64| (frac - x).abs() < 0.04;
        if near(0.0) || near(1.0) {
            let w = if c == 0 {
                1.0
            } else if num % 2 == 0 && c == num / 2 {
                0.78
            } else {
                0.6
            };
            // The backbeat: the counts 2 and 4 of even meters.
            return (w, num % 2 == 0 && c % 2 == 1);
        }
        let w = if near(0.5) {
            0.4
        } else if near(1.0 / 3.0) || near(2.0 / 3.0) {
            0.3
        } else if near(0.25) || near(0.75) {
            0.2
        } else {
            0.15
        };
        (w, false)
    }
}

/// The clips of a track in the stream: (clip, the take as played, output
/// it or only use it as context).
fn track_clips(t: &Track) -> Vec<(&Clip, MidiTake, bool)> {
    let mut v = Vec::new();
    for c in t.clips.iter().filter(|c| !c.mute && c.is_midi()) {
        if c.x.feel_off {
            // A baked clip: its notes from before keep the band's context
            // as it was, so baking one clip never changes the others.
            let src = c.x.pre_feel.as_deref().unwrap_or(c);
            if let Some(take) = played(src) {
                let mut take = take;
                if src.start != c.start {
                    for n in take.notes.iter_mut() {
                        n.0 += src.start - c.start;
                    }
                }
                v.push((&**c, take, false));
            }
            continue;
        }
        if let Some(take) = played(c) {
            v.push((&**c, take, true));
        }
    }
    v
}

/// The take a clip plays (loops and comps written out).
fn played(c: &Clip) -> Option<MidiTake> {
    if c.loop_len().is_some() || !c.comp.is_empty() {
        c.played_midi()
    } else {
        c.midi().cloned()
    }
}

fn clip_len(c: &Clip) -> f64 {
    match &c.data {
        ClipData::Midi { len, .. } => *len,
        _ => 0.0,
    }
}

/// FEEL for the whole project (None: off, or nobody in the band).
pub fn project_map(p: &Project) -> Option<FeelOut> {
    let f: &Feel = p.feel.as_deref().filter(|f| f.on)?;
    let band: Vec<&Track> = p
        .tracks
        .iter()
        .filter(|t| track_role(t).is_some())
        .map(|t| &**t)
        .collect();
    if band.is_empty() {
        return None;
    }
    let sp = f.style.p();
    let cx = Cx {
        p,
        f,
        sp,
        tm: TempoMap::new(&p.time, 48_000),
        seed: f.seed,
        g: (f.amount / sp.amount.max(0.05)).clamp(0.0, 2.5),
        part_starts: p.parts.iter().map(|q| q.start).collect(),
    };
    let mut out = FeelOut::default();
    let lp = (p.looping.on && p.looping.end > p.looping.start + 1e-6)
        .then_some((p.looping.start, p.looping.end));
    // Drums first (the bass locks to the kicks), then bass, then keys.
    let mut kicks: Vec<(f64, f64)> = Vec::new();
    let order = |r: Role| match r {
        Role::Bass => 1,
        Role::Keys | Role::Pad => 2,
        _ => 0,
    };
    let mut band = band;
    band.sort_by_key(|t| track_role(t).map(|(r, _)| order(r)).unwrap_or(3));
    for t in band {
        let (role, tamount) = track_role(t).unwrap_or((Role::Keys, 1.0));
        let clips = track_clips(t);
        let mut evs: Vec<Ev> = Vec::new();
        for (ci, (c, take, _)) in clips.iter().enumerate() {
            let len = clip_len(c);
            for (i, n) in take.notes.iter().enumerate() {
                if n.muted() || n.0 >= len || n.1 <= 0.0 {
                    continue;
                }
                evs.push(Ev {
                    beat: c.start + n.0,
                    len: n.1,
                    key: n.2,
                    vel: n.3,
                    pin: n.4 & NOTE_PIN != 0,
                    role: if role == Role::Kit {
                        kit_key_role(t, n.2)
                    } else {
                        role
                    },
                    clip: ci,
                    idx: i,
                });
            }
        }
        evs.sort_by(|a, b| a.beat.total_cmp(&b.beat).then(a.key.cmp(&b.key)));
        let s = tamount * live_factor(&evs);
        let mut eff: Vec<Eff> = evs
            .iter()
            .map(|e| Eff {
                beat: e.beat,
                len: e.len,
                vel: e.vel,
            })
            .collect();
        let stream = u64::from(t.id).wrapping_mul(0x1000_0001);
        match role {
            Role::Bass => bass(&cx, stream, &evs, s, &kicks, &mut eff),
            Role::Keys | Role::Pad => keys(&cx, stream, &evs, s, role == Role::Pad, &mut eff),
            _ => {
                for r in [
                    Role::Kick,
                    Role::Snare,
                    Role::Hihat,
                    Role::Ride,
                    Role::Toms,
                    Role::Cymbal,
                ] {
                    let ids: Vec<usize> = (0..evs.len()).filter(|&i| evs[i].role == r).collect();
                    if ids.is_empty() {
                        continue;
                    }
                    drums(
                        &cx,
                        stream ^ (r as u64 + 1) << 32,
                        r,
                        &evs,
                        &ids,
                        s,
                        &mut eff,
                    );
                    if r == Role::Kick {
                        kicks.extend(
                            ids.iter()
                                .map(|&i| (evs[i].beat, eff[i].beat - evs[i].beat)),
                        );
                    }
                }
            }
        }
        // Tempo breathing moves the whole band (pinned notes stay).
        for (e, x) in evs.iter().zip(eff.iter_mut()) {
            if !e.pin {
                x.beat += cx.breath(e.beat);
            }
        }
        // Into the clips' takes.
        let mut takes: Vec<Option<MidiTake>> = clips
            .iter()
            .map(|(_, t, outp)| outp.then(|| t.clone()))
            .collect();
        for (e, x) in evs.iter().zip(eff.iter()) {
            let (c, _, _) = &clips[e.clip];
            let Some(take) = takes[e.clip].as_mut() else {
                continue;
            };
            let len = clip_len(c);
            let n = &mut take.notes[e.idx];
            if e.pin {
                continue;
            }
            let mut abs = x.beat;
            // A loop keeps its notes: nothing moves in from outside it or
            // out past its end (early notes inside it are chased).
            if let Some((ls, le)) = lp {
                if e.beat >= le - 1e-9 && abs < le {
                    abs = le;
                } else if e.beat < le && abs >= le - LOOP_GUARD {
                    abs = (le - LOOP_GUARD).max(e.beat.min(le - LOOP_GUARD));
                } else if e.beat < ls && abs >= ls - LOOP_GUARD {
                    abs = ls - LOOP_GUARD;
                }
            }
            let mut at = abs - c.start;
            // Notes stay inside their clip.
            at = at.clamp(0.0, (len - 1e-6).max(0.0));
            let mut l = x.len.max(1e-4);
            // An early note still ends after its own place, so a start or
            // a loop at its place plays it (the chase).
            if at < n.0 {
                l = l.max(n.0 - at + 1e-3);
            }
            *n = Note(at, l, n.2, x.vel, n.4);
        }
        for ((c, _, _), t) in clips.iter().zip(takes) {
            if let Some(mut t) = t {
                t.sort();
                out.clips.insert(c.id, t);
            }
        }
    }
    kicks.clear();
    if f.breathe {
        let end = p.end_beat(&cx.tm).max(4.0);
        let mut b = 0.0;
        while b <= end + 4.0 {
            out.warp.push((b, cx.breath(b)));
            b += 0.25;
        }
    }
    Some(out)
}

/// Less feel for MIDI that was played in (most notes off the 1/32 grid).
fn live_factor(evs: &[Ev]) -> f32 {
    if evs.len() < 8 {
        return 1.0;
    }
    let off = evs
        .iter()
        .filter(|e| {
            let g = e.beat * 8.0;
            (g - g.round()).abs() > 0.06
        })
        .count();
    if off * 10 >= evs.len() * 6 {
        0.5
    } else {
        1.0
    }
}

/// The step around note `k` of `ids` (beats; the smaller gap to a
/// neighbour onset, chords counted once).
fn steps(evs: &[Ev], ids: &[usize]) -> Vec<f64> {
    let n = ids.len();
    let mut out = vec![1.0; n];
    for k in 0..n {
        let b = evs[ids[k]].beat;
        let prev = ids[..k]
            .iter()
            .rev()
            .map(|&i| b - evs[i].beat)
            .find(|d| *d > 1e-3);
        let next = ids[k + 1..]
            .iter()
            .map(|&i| evs[i].beat - b)
            .find(|d| *d > 1e-3);
        out[k] = match (prev, next) {
            (Some(a), Some(c)) => a.min(c),
            (Some(a), None) => a,
            (None, Some(c)) => c,
            (None, None) => 1.0,
        };
    }
    out
}

fn vel(v: u8, f: f32) -> u8 {
    (f32::from(v) * f).round().clamp(1.0, 127.0) as u8
}

/// The fatigue of a stream at each note (0..1): it builds in fast runs
/// and recovers in the breaks (seconds).
fn fatigue(cx: &Cx, evs: &[Ev], ids: &[usize], strength: f32) -> Vec<f32> {
    let mut out = Vec::with_capacity(ids.len());
    let mut e = 0.0f32;
    let mut last: Option<f64> = None;
    for &i in ids {
        let t = cx.tm.beat_to_secs(evs[i].beat);
        let dt = last.map(|l| (t - l).max(0.0) as f32).unwrap_or(10.0);
        if dt > 1e-4 {
            // Play decays slowly, a break recovers faster.
            let tau = if dt > 0.45 { 2.0 } else { 6.0 };
            e *= (-dt / tau).exp();
            let rate = 1.0 / dt.max(1e-3);
            e += smoothstep(5.0, 14.0, rate) * 0.04 * strength;
            last = Some(t);
        }
        out.push(1.0 - (-e).exp());
    }
    out
}

/// Drums: one role's stream on a track.
fn drums(cx: &Cx, stream: u64, role: Role, evs: &[Ev], ids: &[usize], s: f32, eff: &mut [Eff]) {
    let sp = cx.sp;
    let st = steps(evs, ids);
    let fat = fatigue(cx, evs, ids, sp.fatigue);
    let ghost_role = matches!(role, Role::Snare | Role::Toms);
    // Runs of fast notes: hand or foot alternation, fills.
    let mut parity = 0u32;
    let mut run_start = 0usize;
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for k in 1..=ids.len() {
        let gap = if k < ids.len() {
            evs[ids[k]].beat - evs[ids[k - 1]].beat
        } else {
            f64::MAX
        };
        if gap > 0.51 {
            if k - run_start >= 3 {
                runs.push((run_start, k));
            }
            run_start = k;
        }
    }
    let mut prev_t: Option<f64> = None;
    for (k, &i) in ids.iter().enumerate() {
        let e = evs[i];
        if e.pin {
            continue;
        }
        let b = e.beat;
        let step = st[k];
        let secs = cx.tm.beat_to_secs(b);
        let spb = cx.tm.beat_to_secs(b + 1.0) - secs;
        let rate = (1.0 / (step * spb).max(1e-3)) as f32;
        let fast = smoothstep(4.0, 12.0, rate);
        let f = fat[k];
        let en = cx.f.energy_at(cx.p, b);
        let (w, backbeat) = cx.weight(b);
        let q = (b * 3840.0).round() as i64 as u64;
        // Alternating limbs in a fast run (a break of 0.3 s resets).
        if let Some(pt) = prev_t {
            if secs - pt > 0.3 {
                parity = 0;
            } else if secs - pt > 1e-4 {
                parity += 1;
            }
        }
        prev_t = Some(secs);
        let weak = rate > 7.0 && parity % 2 == 1;
        // --- velocity
        let ghost = ghost_role && e.vel < 50;
        let gscale = if ghost { 0.3 } else { 1.0 };
        let acc_depth = sp.accent * cx.f.more.accent * (0.6 + 0.8 * en) * (1.0 - 0.6 * fast);
        let mut fv = 1.0 + acc_depth * (w - 0.55) * s * gscale;
        match role {
            Role::Hihat if backbeat => fv *= 1.0 - 0.10 * s,
            Role::Ride if backbeat => fv *= 1.0 - 0.05 * s,
            Role::Snare if backbeat && !ghost => fv *= 1.0 + 0.05 * s,
            Role::Cymbal => {
                let at_part = cx.part_starts.iter().any(|p| (p - b).abs() < 0.02);
                let (bar, c, frac) = cx.tm.bar_of(b);
                let phrase = c == 0 && frac < 0.04 && bar % 4 == 0;
                fv *= if at_part || phrase {
                    1.0 + 0.08 * s
                } else {
                    1.0 - 0.04 * s
                };
            }
            _ => {}
        }
        // Density: fast notes lower and more even.
        fv *= 1.0 - sp.fast_drop * fast * s;
        let range = sp.vrange * (1.0 - 0.7 * fast) * gscale;
        let r1 = unit(cx.seed, stream, q);
        let rs = smooth(cx.seed, stream ^ 0xD1, b * 1.5);
        fv *= 1.0 + range * (0.55 * r1 + 0.45 * rs) * s;
        // Fatigue and the weaker limb.
        fv *= 1.0 - 0.12 * f * s;
        if weak {
            fv *= 1.0 - if role == Role::Kick { 0.07 } else { 0.05 } * s;
        }
        // Energy.
        fv *= 0.86 + 0.28 * en;
        // Fills rise (toms, snare runs).
        if matches!(role, Role::Toms | Role::Snare) {
            if let Some(&(a, z)) = runs.iter().find(|(a, z)| k >= *a && k < *z) {
                let fill = role == Role::Toms || (z - a >= 4 && rate > 6.0);
                if fill && !ghost {
                    let t = (k - a) as f32 / ((z - a - 1).max(1)) as f32;
                    fv *= 1.0 + 0.18 * (t - 0.6) * s;
                }
            }
        }
        let mut v = vel(e.vel, fv);
        if ghost {
            v = v.min(e.vel.saturating_add(4)).min(49);
        }
        // --- timing (beats)
        let unit_b = step.clamp(1.0 / 24.0, 0.25);
        let wob = (1.0 + 1.5 * f) * if weak { 1.3 } else { 1.0 };
        let j = (0.6 * smooth(cx.seed, stream ^ 0x71, b * 2.0)
            + 0.4 * unit(cx.seed, stream ^ 0x72, q))
            * sp.timing
            * s
            * wob;
        let jit = (f64::from(j) * unit_b).clamp(-0.45 * step, 0.45 * step);
        let place = match role {
            Role::Hihat | Role::Ride => sp.hat,
            Role::Snare => sp.snare,
            _ => 0.0,
        };
        let mut off = cx.band(b) + jit + f64::from(place * s) + cx.push() * f64::from(s);
        off -= f64::from((en - 0.5) * 2.0 * sp.rush * s);
        if weak {
            off += 0.002 * f64::from(s);
        }
        let off = off.clamp(-0.08, 0.08);
        eff[i] = Eff {
            beat: b + off,
            len: e.len,
            vel: v,
        };
    }
}

/// Bass: locks to the kick (or lays back), with a length feel.
fn bass(cx: &Cx, stream: u64, evs: &[Ev], s: f32, kicks: &[(f64, f64)], eff: &mut [Eff]) {
    let sp = cx.sp;
    let ids: Vec<usize> = (0..evs.len()).collect();
    let st = steps(evs, &ids);
    let fat = fatigue(cx, evs, &ids, sp.fatigue * 0.5);
    for (k, &i) in ids.iter().enumerate() {
        let e = evs[i];
        if e.pin {
            continue;
        }
        let b = e.beat;
        let step = st[k];
        let spb = cx.tm.beat_to_secs(b + 1.0) - cx.tm.beat_to_secs(b);
        let rate = (1.0 / (step * spb).max(1e-3)) as f32;
        let fast = smoothstep(4.0, 12.0, rate);
        let en = cx.f.energy_at(cx.p, b);
        let (w, _) = cx.weight(b);
        let q = (b * 3840.0).round() as i64 as u64;
        let mut fv = 1.0 + 0.5 * sp.accent * cx.f.more.accent * (w - 0.55) * s;
        fv *= 1.0 - 0.6 * sp.fast_drop * fast * s;
        fv *= 1.0 + sp.vrange * 0.7 * (1.0 - 0.6 * fast) * unit(cx.seed, stream, q) * s;
        fv *= 1.0 - 0.08 * fat[k] * s;
        fv *= 0.9 + 0.2 * en;
        let v = vel(e.vel, fv);
        // Timing: its own, or the kick's where one is at the same place.
        let unit_b = step.clamp(1.0 / 24.0, 0.25);
        let j = (0.6 * smooth(cx.seed, stream ^ 0x71, b * 2.0)
            + 0.4 * unit(cx.seed, stream ^ 0x72, q))
            * sp.timing
            * 0.8
            * s;
        let own = cx.band(b)
            + (f64::from(j) * unit_b).clamp(-0.45 * step, 0.45 * step)
            + f64::from(sp.lay * s)
            + cx.push() * f64::from(s)
            - f64::from((en - 0.5) * 2.0 * sp.rush * s);
        let kick = {
            let at = kicks.partition_point(|x| x.0 < b - 1.0 / 32.0);
            kicks[at..]
                .iter()
                .take_while(|x| x.0 <= b + 1.0 / 32.0)
                .min_by(|x, y| (x.0 - b).abs().total_cmp(&(y.0 - b).abs()))
                .map(|x| x.1)
        };
        let off = match kick {
            Some(ko) => {
                let lock = f64::from(sp.lock);
                lock * ko + (1.0 - lock) * own
            }
            None => own,
        }
        .clamp(-0.08, 0.08);
        // Length: doom styles lean legato, tight ones shorter, all vary.
        let next_on = evs[i + 1..].iter().map(|x| x.beat).find(|x| *x > b + 1e-3);
        let lf = 1.0
            + f64::from(sp.length * cx.f.more.length * s)
                * f64::from(unit(cx.seed, stream ^ 0x1e, q))
            + f64::from((sp.lay * 4.0 - 0.03) * s * cx.f.more.length);
        let mut len = (e.len * lf.clamp(0.5, 1.5)).max(e.len * 0.3);
        if let Some(nx) = next_on {
            // Never into the next note when it was not legato before.
            if e.beat + e.len <= nx + 1e-6 {
                len = len.min(nx - b - 0.005).max(e.len * 0.3);
            }
        }
        eff[i] = Eff {
            beat: b + off,
            len,
            vel: v,
        };
    }
}

/// Keys and pads: chord spread, top voice, left hand, lengths, rubato.
fn keys(cx: &Cx, stream: u64, evs: &[Ev], s: f32, pad: bool, eff: &mut [Eff]) {
    let sp = cx.sp;
    let ids: Vec<usize> = (0..evs.len()).collect();
    let st = steps(evs, &ids);
    let k_t = if pad { 0.3 } else { 1.0 };
    let two_hands = evs.iter().any(|e| e.key >= 60) && evs.iter().any(|e| e.key < 55);
    // Chords: onsets within 0.03 beats.
    let mut chord = vec![(0usize, 1usize); evs.len()];
    let mut anchor = vec![0.0f64; evs.len()];
    let mut a = 0;
    while a < evs.len() {
        let mut z = a + 1;
        while z < evs.len() && evs[z].beat - evs[a].beat < 0.03 {
            z += 1;
        }
        let mut members: Vec<usize> = (a..z).collect();
        members.sort_by_key(|&i| evs[i].key);
        for (r, &i) in members.iter().enumerate() {
            chord[i] = (r, members.len());
            anchor[i] = evs[a].beat;
        }
        a = z;
    }
    for (k, &i) in ids.iter().enumerate() {
        let e = evs[i];
        if e.pin {
            continue;
        }
        let b = e.beat;
        let step = st[k];
        let spb = cx.tm.beat_to_secs(b + 1.0) - cx.tm.beat_to_secs(b);
        let rate = (1.0 / (step * spb).max(1e-3)) as f32;
        let fast = smoothstep(4.0, 12.0, rate);
        let en = cx.f.energy_at(cx.p, b);
        let (w, _) = cx.weight(b);
        let q = (b * 3840.0).round() as i64 as u64 ^ u64::from(e.key) << 48;
        let (rank, n) = chord[i];
        // Velocity.
        let acc = if pad { 0.2 } else { 0.4 };
        let mut fv = 1.0 + acc * sp.accent * cx.f.more.accent * (w - 0.55) * s;
        fv *= 1.0 - 0.5 * sp.fast_drop * fast * s;
        let rv = if pad { 0.5 } else { 0.8 };
        fv *= 1.0
            + sp.vrange
                * rv
                * (1.0 - 0.6 * fast)
                * (0.5 * unit(cx.seed, stream, q) + 0.5 * smooth(cx.seed, stream ^ 0xD1, b * 0.5))
                * s;
        let top = cx.f.more.top;
        if n >= 2 {
            if rank + 1 == n {
                fv *= 1.0 + 0.10 * top * s;
            } else {
                fv *= 1.0 - 0.03 * top * s;
            }
        }
        let left = two_hands && e.key < 55;
        if left {
            fv *= 1.0 - 0.07 * s;
        }
        fv *= 0.9 + 0.2 * en;
        let v = vel(e.vel, fv);
        // Timing.
        let unit_b = step.clamp(1.0 / 24.0, 0.25);
        // A chord is one hand: its notes share the timing.
        let qa = (anchor[i] * 3840.0).round() as i64 as u64;
        let j = (0.6 * smooth(cx.seed, stream ^ 0x71, anchor[i] * 2.0)
            + 0.4 * unit(cx.seed, stream ^ 0x72, qa))
            * sp.timing
            * k_t
            * s;
        let mut off = cx.band(b) + (f64::from(j) * unit_b).clamp(-0.45 * step, 0.45 * step);
        // Rubato: slow phrase breathing of the track.
        off += f64::from(smooth(cx.seed, stream ^ 0x2B, b * 0.25) * sp.rubato * s);
        if n >= 2 {
            let roll = f64::from(sp.spread * cx.f.more.spread * s * if pad { 0.5 } else { 1.0 })
                * (0.7 + 0.3 * f64::from(unit(cx.seed, stream ^ 0x5E, (b * 64.0) as i64 as u64)));
            off += roll * rank as f64 / (n - 1) as f64;
        }
        if left {
            off += 0.004 * f64::from(s);
        }
        off += cx.push() * f64::from(s);
        let off = off.clamp(-0.08, 0.12);
        let lv = sp.length * cx.f.more.length * s * if pad { 0.4 } else { 1.0 };
        let len =
            (e.len * (1.0 + f64::from(lv * unit(cx.seed, stream ^ 0x1e, q)))).max(e.len * 0.3);
        eff[i] = Eff {
            beat: b + off,
            len,
            vel: v,
        };
    }
}

// ----------------------------------------------------------- bake

/// BAKE: write the feel into `clips` (real notes, FEEL off for each),
/// keeping each clip as it was for RESTORE PRE-FEEL. Returns how many
/// were baked.
pub fn bake(p: &mut Project, clips: &[u32]) -> Result<usize, String> {
    let Some(map) = project_map(p) else {
        return Err("FEEL is off: nothing to bake".into());
    };
    let mut n = 0;
    for t in p.tracks.iter_mut() {
        if !t
            .clips
            .iter()
            .any(|c| clips.contains(&c.id) && map.clips.contains_key(&c.id))
        {
            continue;
        }
        let t = std::sync::Arc::make_mut(t);
        for c in t.clips.iter_mut() {
            let Some(take) = map.clips.get(&c.id).filter(|_| clips.contains(&c.id)) else {
                continue;
            };
            let mut orig = (**c).clone();
            orig.x.pre_feel = None;
            let len = clip_len(c);
            let mut baked = Clip {
                id: c.id,
                start: c.start,
                name: c.name.clone(),
                mute: c.mute,
                take: 0,
                data: ClipData::Midi {
                    len,
                    takes: vec![take.clone()],
                    looped: None,
                },
                color: c.color,
                comp: Vec::new(),
                x: Default::default(),
            };
            baked.x.reroll = c.x.reroll;
            baked.x.feel_off = true;
            baked.x.pre_feel = Some(Box::new(orig));
            *c = std::sync::Arc::new(baked);
            n += 1;
        }
    }
    if n == 0 {
        return Err("nothing to bake (FEEL plays none of these clips)".into());
    }
    Ok(n)
}

/// RESTORE PRE-FEEL: the clips as they were before BAKE (FEEL plays them
/// again). Their place, name and mute stay as they are now.
pub fn restore(p: &mut Project, clips: &[u32]) -> Result<usize, String> {
    let mut n = 0;
    for t in p.tracks.iter_mut() {
        if !t
            .clips
            .iter()
            .any(|c| clips.contains(&c.id) && c.x.pre_feel.is_some())
        {
            continue;
        }
        let t = std::sync::Arc::make_mut(t);
        for c in t.clips.iter_mut() {
            if !clips.contains(&c.id) {
                continue;
            }
            let Some(orig) = std::sync::Arc::make_mut(c).x.pre_feel.take() else {
                continue;
            };
            let mut o = *orig;
            o.start = c.start;
            o.name = c.name.clone();
            o.mute = c.mute;
            o.x.feel_off = false;
            o.x.pre_feel = None;
            *c = std::sync::Arc::new(o);
            n += 1;
        }
    }
    if n == 0 {
        return Err("no clip here keeps its notes from before FEEL".into());
    }
    Ok(n)
}

/// DISCARD PRE-FEEL: forget the notes kept for RESTORE.
pub fn discard(p: &mut Project, clips: &[u32]) -> usize {
    let mut n = 0;
    for t in p.tracks.iter_mut() {
        if !t
            .clips
            .iter()
            .any(|c| clips.contains(&c.id) && c.x.pre_feel.is_some())
        {
            continue;
        }
        let t = std::sync::Arc::make_mut(t);
        for c in t.clips.iter_mut().filter(|c| clips.contains(&c.id)) {
            if std::sync::Arc::make_mut(c).x.pre_feel.take().is_some() {
                n += 1;
            }
        }
    }
    n
}

/// Whether moving the feel now would move notes under recorded audio
/// (tempo breathing on, audio clips in the project): LOCK FEEL is
/// offered.
pub fn audio_under(p: &Project) -> bool {
    p.tracks
        .iter()
        .any(|t| t.kind == TrackKind::Audio && t.clips.iter().any(|c| !c.is_midi()))
}

/// Where the click is moved by tempo breathing, in samples (sample,
/// offset), for the compiled program.
pub fn warp_samples(out: &FeelOut, tm: &TempoMap) -> Vec<(i64, f32)> {
    out.warp
        .iter()
        .map(|&(b, o)| {
            let s = tm.beat_to_sample(b);
            (s.round() as i64, (tm.beat_to_sample(b + o) - s) as f32)
        })
        .collect()
}
