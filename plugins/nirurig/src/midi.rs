//! MIDI control (1.4): program changes pick presets, controllers switch
//! pedals, move knobs (expression pedals with a range and a curve), tap
//! the tempo, show the tuner and the stage view, and step presets, songs
//! and banks. A controller profile (FCB1010, generic boards, M-VAVE
//! Chocolate, Morningstar, Line 6) gives the default mappings; MIDI LEARN
//! makes or replaces one. Kept in `~/.config/nirurig/midi.toml`: global
//! mappings and, optionally, mappings for one preset (by name), which
//! win over a global one on the same controller while that preset plays.
//!
//! The audio thread works on `Rt`, a fixed-size copy of the mappings in
//! force (no allocation, no lock), and `Handler` turns each MIDI event
//! into `Act`s: parameter moves, the live volume, the tap, the stage view,
//! learned controllers and commands for the live thread (`Cmd`).
use crate::conf::{self, Doc, Table, Val};
use crate::params::*;
use niruaudio::plugin::{Note, NoteKind};

/// What sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Src {
    /// A controller number.
    Cc(u8),
    /// A note (some boards send notes from their switches).
    Note(u8),
}

impl Src {
    pub fn label(&self) -> String {
        match self {
            Src::Cc(n) => format!("CC {n}"),
            Src::Note(n) => format!("NOTE {n}"),
        }
    }
}

/// What a mapping moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// Any parameter: a knob over its range (min, max, curve), a switch
    /// (two options) on and off.
    Param(usize),
    /// A pedal slot on and off (p1..p4, l1, l2).
    Slot(usize),
    /// The knob of the first HOWL (wah) pedal in the chain.
    Wah,
    /// The live volume pedal (after the rig, not saved in presets).
    Volume,
    Tap,
    Tuner,
    Stage,
    Next,
    Prev,
    SongNext,
    SongPrev,
    BankUp,
    BankDown,
    /// Footswitch `n` (0-based) of the bank or song.
    Pick(u8),
    /// The A or B variant of the slot (B: its second preset).
    VarA,
    VarB,
    VarToggle,
}

/// The named targets, as written in `midi.toml`.
const NAMES: &[(&str, Target)] = &[
    ("p1", Target::Slot(0)),
    ("p2", Target::Slot(1)),
    ("p3", Target::Slot(2)),
    ("p4", Target::Slot(3)),
    ("l1", Target::Slot(4)),
    ("l2", Target::Slot(5)),
    ("mod", Target::Param(MOD_ON)),
    ("delay", Target::Param(DLY_ON)),
    ("reverb", Target::Param(REV_ON)),
    ("dual", Target::Param(DUAL)),
    ("freeze", Target::Param(REV_FREEZE)),
    ("wah", Target::Wah),
    ("volume", Target::Volume),
    ("tap", Target::Tap),
    ("tuner", Target::Tuner),
    ("stage", Target::Stage),
    ("next", Target::Next),
    ("prev", Target::Prev),
    ("song_next", Target::SongNext),
    ("song_prev", Target::SongPrev),
    ("bank_up", Target::BankUp),
    ("bank_down", Target::BankDown),
    ("a", Target::VarA),
    ("b", Target::VarB),
    ("ab", Target::VarToggle),
];

impl Target {
    /// The name in `midi.toml`.
    pub fn key(&self) -> String {
        if let Some((n, _)) = NAMES.iter().find(|(_, t)| t == self) {
            return n.to_string();
        }
        match self {
            Target::Pick(k) => format!("slot{}", k + 1),
            Target::Param(i) => format!("param:{}", PARAMS[*i].key),
            _ => String::new(),
        }
    }

    pub fn from_key(k: &str) -> Option<Target> {
        let k = k.trim().to_lowercase();
        if let Some((_, t)) = NAMES.iter().find(|(n, _)| *n == k) {
            return Some(*t);
        }
        if let Some(n) = k.strip_prefix("slot") {
            let n: u8 = n.parse().ok()?;
            return (1..=16).contains(&n).then(|| Target::Pick(n - 1));
        }
        let p = k.strip_prefix("param:")?;
        PARAMS.iter().position(|i| i.key == p).map(Target::Param)
    }

    /// For people: "PEDAL 1", "DELAY ON", "GAIN".
    pub fn label(&self) -> String {
        match self {
            Target::Slot(s) => crate::live::slot_label(*s),
            Target::Param(MOD_ON) => "MODULATION".into(),
            Target::Param(DLY_ON) => "DELAY".into(),
            Target::Param(REV_ON) => "REVERB".into(),
            Target::Param(i) => PARAMS[*i].name.to_uppercase(),
            Target::Wah => "WAH".into(),
            Target::Volume => "VOLUME".into(),
            Target::Tap => "TAP TEMPO".into(),
            Target::Tuner => "TUNER".into(),
            Target::Stage => "STAGE VIEW".into(),
            Target::Next => "NEXT PRESET".into(),
            Target::Prev => "PREVIOUS PRESET".into(),
            Target::SongNext => "NEXT SONG".into(),
            Target::SongPrev => "PREVIOUS SONG".into(),
            Target::BankUp => "BANK UP".into(),
            Target::BankDown => "BANK DOWN".into(),
            Target::Pick(k) => format!("SWITCH {}", k + 1),
            Target::VarA => "VARIANT A".into(),
            Target::VarB => "VARIANT B".into(),
            Target::VarToggle => "A/B".into(),
        }
    }

    /// Whether it follows a controller's value (a knob) rather than
    /// switching.
    pub fn continuous(&self) -> bool {
        match self {
            Target::Wah | Target::Volume => true,
            Target::Param(i) => !is_switch(*i),
            _ => false,
        }
    }
}

/// A parameter that is on or off (two options).
pub fn is_switch(i: usize) -> bool {
    let p = &PARAMS[i];
    p.steps() == 1
}

/// How a switch target follows its controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Every press (a value of 64 or more) flips it: for boards whose
    /// switches send a value when pressed (and maybe 0 when let go).
    Toggle,
    /// On at 64 or more, off below: for boards that latch (send 127, then
    /// 0 on the next press).
    Value,
    /// On while held.
    Momentary,
}

impl Mode {
    pub fn key(&self) -> &'static str {
        match self {
            Mode::Toggle => "toggle",
            Mode::Value => "value",
            Mode::Momentary => "momentary",
        }
    }

    fn from_key(k: &str) -> Option<Mode> {
        match k.trim().to_lowercase().as_str() {
            "toggle" => Some(Mode::Toggle),
            "value" | "latch" => Some(Mode::Value),
            "momentary" | "hold" => Some(Mode::Momentary),
            _ => None,
        }
    }
}

/// An expression curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Curve {
    Linear,
    /// Slow at the heel (a volume pedal's audio taper): x squared.
    Slow,
    /// Fast at the heel: 1 - (1 - x) squared.
    Fast,
}

impl Curve {
    pub fn key(&self) -> &'static str {
        match self {
            Curve::Linear => "linear",
            Curve::Slow => "slow",
            Curve::Fast => "fast",
        }
    }

    fn from_key(k: &str) -> Option<Curve> {
        match k.trim().to_lowercase().as_str() {
            "linear" => Some(Curve::Linear),
            "slow" | "log" | "audio" => Some(Curve::Slow),
            "fast" | "exp" => Some(Curve::Fast),
            _ => None,
        }
    }

    pub fn apply(&self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Curve::Linear => x,
            Curve::Slow => x * x,
            Curve::Fast => 1.0 - (1.0 - x) * (1.0 - x),
        }
    }
}

/// One mapping.
#[derive(Clone, Debug, PartialEq)]
pub struct Mapping {
    pub src: Src,
    /// MIDI channel 1..16, 0 any.
    pub ch: u8,
    pub target: Target,
    /// The range a knob moves over, 0..1 of the parameter's range (min
    /// may be above max: the pedal works backwards).
    pub lo: f32,
    pub hi: f32,
    pub curve: Curve,
    pub mode: Mode,
    /// "" for every preset, else only while this preset plays.
    pub preset: String,
}

impl Mapping {
    pub fn new(src: Src, target: Target) -> Mapping {
        Mapping {
            src,
            ch: 0,
            target,
            lo: 0.0,
            hi: 1.0,
            curve: if target == Target::Volume {
                Curve::Slow
            } else {
                Curve::Linear
            },
            mode: Mode::Toggle,
            preset: String::new(),
        }
    }

    fn mode(mut self, m: Mode) -> Mapping {
        self.mode = m;
        self
    }

    fn to_table(&self) -> Table {
        let mut t = Table::new("map", true);
        match self.src {
            Src::Cc(n) => t.set_num("cc", n as f64),
            Src::Note(n) => t.set_num("note", n as f64),
        }
        if self.ch > 0 {
            t.set_num("channel", self.ch as f64);
        }
        t.set_text("target", &self.target.key());
        if self.target.continuous() {
            if self.lo != 0.0 || self.hi != 1.0 {
                t.set_num("min", (self.lo * 100.0).round() as f64);
                t.set_num("max", (self.hi * 100.0).round() as f64);
            }
            if self.curve != Curve::Linear {
                t.set_text("curve", self.curve.key());
            }
        } else if self.mode != Mode::Toggle {
            t.set_text("mode", self.mode.key());
        }
        if !self.preset.is_empty() {
            t.set_text("preset", &self.preset);
        }
        t
    }

    fn from_table(t: &Table) -> Option<Mapping> {
        let src = match (t.num("cc"), t.num("note")) {
            (Some(n), _) if (0.0..128.0).contains(&n) => Src::Cc(n as u8),
            (_, Some(n)) if (0.0..128.0).contains(&n) => Src::Note(n as u8),
            _ => return None,
        };
        let target = Target::from_key(&t.text("target")?)?;
        let mut m = Mapping::new(src, target);
        m.ch = t
            .num("channel")
            .map(|c| c.clamp(0.0, 16.0) as u8)
            .unwrap_or(0);
        m.lo = t
            .num("min")
            .map(|v| (v / 100.0) as f32)
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        m.hi = t
            .num("max")
            .map(|v| (v / 100.0) as f32)
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        if let Some(c) = t.text("curve").and_then(|c| Curve::from_key(&c)) {
            m.curve = c;
        }
        if let Some(md) = t.text("mode").and_then(|c| Mode::from_key(&c)) {
            m.mode = md;
        }
        m.preset = t.text("preset").unwrap_or_default();
        Some(m)
    }
}

/// How program change picks a preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PcMode {
    /// Program n is the n-th preset of the bank list (bank n / size,
    /// switch n % size; Bank Select adds 128 per step), or song n of a set
    /// list: for boards that keep their own banks (the FCB1010).
    Absolute,
    /// Program n is switch n % size of the current bank or song.
    Bank,
}

/// The MIDI settings (`midi.toml`).
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub profile: String,
    /// Listen to this channel only (1..16), 0 all.
    pub channel: u8,
    pub pc: bool,
    pub pc_mode: PcMode,
    pub bank_select: bool,
    pub maps: Vec<Mapping>,
}

impl Default for Settings {
    fn default() -> Settings {
        profile("generic").map(|p| p.settings()).unwrap()
    }
}

pub const FILE: &str = "midi.toml";

impl Settings {
    pub fn parse(text: &str) -> Settings {
        let (doc, _) = conf::parse(text);
        let top = doc.top();
        let mut s = Settings {
            profile: top.text("profile").unwrap_or_else(|| "generic".into()),
            channel: top
                .num("channel")
                .map(|c| c.clamp(0.0, 16.0) as u8)
                .unwrap_or(0),
            pc: top.flag("program_change").unwrap_or(true),
            pc_mode: match top.text("pc_mode").as_deref() {
                Some("bank") => PcMode::Bank,
                _ => PcMode::Absolute,
            },
            bank_select: top.flag("bank_select").unwrap_or(true),
            maps: Vec::new(),
        };
        s.maps = doc.all("map").filter_map(Mapping::from_table).collect();
        s
    }

    pub fn write(&self) -> String {
        let mut doc = Doc::default();
        let top = doc.top_mut();
        top.set_text("profile", &self.profile);
        top.set_num("channel", self.channel as f64);
        top.set("program_change", Val::Bool(self.pc));
        top.set_text(
            "pc_mode",
            match self.pc_mode {
                PcMode::Absolute => "absolute",
                PcMode::Bank => "bank",
            },
        );
        top.set("bank_select", Val::Bool(self.bank_select));
        for m in &self.maps {
            doc.push(m.to_table());
        }
        conf::write(
            &doc,
            "NIRURIG MIDI: the controller profile and the mappings.\n\
             channel: 1 to 16, 0 listens to all. pc_mode: absolute (program n is\n\
             preset n of the bank list, or song n) or bank (switch n of the bank).\n\
             [[map]]: cc or note, target, then min/max (0..100) and curve (linear,\n\
             slow, fast) for knobs, mode (toggle, value, momentary) for switches,\n\
             channel, and preset to keep it to one preset. See NIRURIG's NOTES.md.",
        )
    }

    pub fn load() -> Settings {
        conf::read(FILE)
            .map(|t| Settings::parse(&t))
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        conf::save(FILE, &self.write())
    }

    /// Make `src` (on channel `ch`) move `target`, for every preset or
    /// only for `preset`: a mapping of the same controller, or of the same
    /// target, in that scope goes (a learn replaces).
    pub fn learn(&mut self, src: Src, ch: u8, target: Target, preset: &str) {
        self.maps
            .retain(|m| m.preset != preset || (m.src != src && m.target != target));
        let mut m = Mapping::new(src, target);
        m.ch = if self.channel > 0 { 0 } else { ch };
        m.preset = preset.to_string();
        self.maps.push(m);
    }

    /// Forget every mapping of `target` in the scope of `preset`.
    pub fn forget(&mut self, target: Target, preset: &str) {
        self.maps
            .retain(|m| m.preset != preset || m.target != target);
    }

    /// The mappings in force while `preset` plays: the preset's own, then
    /// the global ones on controllers the preset does not use.
    pub fn in_force(&self, preset: &str) -> Vec<&Mapping> {
        let own: Vec<&Mapping> = self
            .maps
            .iter()
            .filter(|m| !m.preset.is_empty() && m.preset == preset)
            .collect();
        let mut out = own.clone();
        for m in self.maps.iter().filter(|m| m.preset.is_empty()) {
            if !own.iter().any(|o| o.src == m.src) {
                out.push(m);
            }
        }
        out
    }

    /// The controller (and channel) a target listens to while `preset`
    /// plays, for the editor ("CC 27").
    pub fn source_of(&self, target: Target, preset: &str) -> Option<&Mapping> {
        self.in_force(preset)
            .into_iter()
            .find(|m| m.target == target)
    }
}

// ---- Profiles ---------------------------------------------------------------------

/// A controller profile: default mappings for a board, editable after.
pub struct Profile {
    pub id: &'static str,
    pub name: &'static str,
    /// What the board must send for it (one line for the MIDI page).
    pub about: &'static str,
    /// Presets per bank that match the board's switches.
    pub bank_size: usize,
    pub pc_mode: PcMode,
    pub maps: fn() -> Vec<Mapping>,
}

impl Profile {
    pub fn settings(&self) -> Settings {
        Settings {
            profile: self.id.into(),
            channel: 0,
            pc: true,
            pc_mode: self.pc_mode,
            bank_select: true,
            maps: (self.maps)(),
        }
    }
}

fn cc(n: u8, t: Target) -> Mapping {
    Mapping::new(Src::Cc(n), t)
}

fn exp(n: u8, t: Target) -> Mapping {
    let mut m = cc(n, t);
    if t == Target::Volume {
        m.curve = Curve::Slow;
    }
    m
}

pub const PROFILES: &[Profile] = &[
    Profile {
        id: "generic",
        name: "GENERIC MIDI",
        about: "Program change picks presets; learn the rest",
        bank_size: 5,
        pc_mode: PcMode::Absolute,
        maps: Vec::new,
    },
    Profile {
        id: "generic5",
        name: "GENERIC 5 SWITCH",
        about: "CC 20-24 switches 1-5, CC 25/26 bank down/up, CC 11 wah, CC 7 volume",
        bank_size: 5,
        pc_mode: PcMode::Bank,
        maps: || {
            let mut v: Vec<Mapping> = (0..5).map(|k| cc(20 + k, Target::Pick(k))).collect();
            v.push(cc(25, Target::BankDown));
            v.push(cc(26, Target::BankUp));
            v.push(cc(30, Target::Tap));
            v.push(cc(31, Target::Tuner));
            v.push(exp(11, Target::Wah));
            v.push(exp(7, Target::Volume));
            v
        },
    },
    Profile {
        id: "generic10",
        name: "GENERIC 10 SWITCH",
        about: "Program change 0-9 picks; CC 80-87 stomps, tap, tuner, stage; CC 11 wah, CC 7 volume",
        bank_size: 10,
        pc_mode: PcMode::Bank,
        maps: || {
            vec![
                cc(80, Target::Slot(0)),
                cc(81, Target::Slot(1)),
                cc(82, Target::Slot(2)),
                cc(83, Target::Param(DLY_ON)),
                cc(84, Target::Param(REV_ON)),
                cc(85, Target::Tap),
                cc(86, Target::Tuner),
                cc(87, Target::Stage),
                cc(88, Target::BankDown),
                cc(89, Target::BankUp),
                exp(11, Target::Wah),
                exp(7, Target::Volume),
            ]
        },
    },
    Profile {
        id: "fcb1010",
        name: "BEHRINGER FCB1010",
        about: "Factory: program change 0-99 over banks of 10, pedal A CC 27 (wah), pedal B CC 7 (volume)",
        bank_size: 10,
        pc_mode: PcMode::Absolute,
        maps: || vec![exp(27, Target::Wah), exp(7, Target::Volume)],
    },
    Profile {
        id: "fcb1010-uno",
        name: "FCB1010 UNO",
        about: "UnO stompbox mode: switches 1-5 latch CC 80-84, 6-10 program change, pedals CC 27 and 7",
        bank_size: 5,
        pc_mode: PcMode::Bank,
        maps: || {
            vec![
                cc(80, Target::Slot(0)).mode(Mode::Value),
                cc(81, Target::Slot(1)).mode(Mode::Value),
                cc(82, Target::Slot(2)).mode(Mode::Value),
                cc(83, Target::Param(DLY_ON)).mode(Mode::Value),
                cc(84, Target::Param(REV_ON)).mode(Mode::Value),
                exp(27, Target::Wah),
                exp(7, Target::Volume),
            ]
        },
    },
    Profile {
        id: "chocolate",
        name: "M-VAVE CHOCOLATE",
        about: "Four switches send program change in banks of 4; exp jack CC 11 (wah)",
        bank_size: 4,
        pc_mode: PcMode::Bank,
        maps: || vec![exp(11, Target::Wah)],
    },
    Profile {
        id: "mc6",
        name: "MORNINGSTAR MC6",
        about: "Program A-E to send PC 0-4, F to CC 64 (tap), F long to CC 65 (tuner), exp CC 11",
        bank_size: 5,
        pc_mode: PcMode::Bank,
        maps: || {
            vec![
                cc(64, Target::Tap),
                cc(65, Target::Tuner),
                cc(66, Target::BankDown),
                cc(67, Target::BankUp),
                exp(11, Target::Wah),
                exp(7, Target::Volume),
            ]
        },
    },
    Profile {
        id: "mc8",
        name: "MORNINGSTAR MC8",
        about: "Program A-E to PC 0-4, F-H to CC 80-82 (pedals 1-3), long presses CC 64-66",
        bank_size: 5,
        pc_mode: PcMode::Bank,
        maps: || {
            vec![
                cc(80, Target::Slot(0)),
                cc(81, Target::Slot(1)),
                cc(82, Target::Slot(2)),
                cc(64, Target::Tap),
                cc(65, Target::Tuner),
                cc(66, Target::Stage),
                cc(67, Target::BankDown),
                cc(68, Target::BankUp),
                exp(11, Target::Wah),
                exp(7, Target::Volume),
            ]
        },
    },
    Profile {
        id: "fbv",
        name: "LINE 6 FBV (MIDI)",
        about: "FBV 3 or an FBV through a MIDI bridge: PC per switch, CC 1 wah, CC 7 volume, CC 64 tap",
        bank_size: 4,
        pc_mode: PcMode::Bank,
        maps: || {
            vec![
                exp(1, Target::Wah),
                exp(7, Target::Volume),
                cc(64, Target::Tap),
                cc(69, Target::Tuner),
            ]
        },
    },
];

pub fn profile(id: &str) -> Option<&'static Profile> {
    PROFILES.iter().find(|p| p.id == id)
}

// ---- The audio thread's copy ----------------------------------------------------------

/// The most mappings in force at once.
pub const MAX_MAPS: usize = 96;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ent {
    pub src: Src,
    pub ch: u8,
    pub target: Target,
    pub lo: f32,
    pub hi: f32,
    pub curve: Curve,
    pub mode: Mode,
}

/// The mappings in force, for the audio thread (copied without
/// allocation).
#[derive(Clone, Copy, Debug)]
pub struct Rt {
    pub ents: [Option<Ent>; MAX_MAPS],
    pub channel: u8,
    pub pc: bool,
    pub bank_select: bool,
}

impl Default for Rt {
    fn default() -> Rt {
        Rt {
            ents: [None; MAX_MAPS],
            channel: 0,
            pc: true,
            bank_select: true,
        }
    }
}

impl Rt {
    pub fn build(s: &Settings, preset: &str) -> Rt {
        let mut rt = Rt {
            channel: s.channel,
            pc: s.pc,
            bank_select: s.bank_select,
            ..Rt::default()
        };
        for (slot, m) in rt.ents.iter_mut().zip(s.in_force(preset)) {
            *slot = Some(Ent {
                src: m.src,
                ch: m.ch,
                target: m.target,
                lo: m.lo,
                hi: m.hi,
                curve: m.curve,
                mode: m.mode,
            });
        }
        rt
    }

    /// Whether any mapping listens to controller `cc`.
    pub fn uses_cc(&self, cc: u8) -> bool {
        self.ents.iter().flatten().any(|e| e.src == Src::Cc(cc))
    }
}

/// A command for the live thread (it may load a preset).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// Program change `n` with the bank select in force, as one number:
    /// bank * 128 + program. The bank is CC 0 alone when a board sends
    /// only that (most do), else CC 0 * 128 + CC 32.
    Program(u32),
    Next,
    Prev,
    SongNext,
    SongPrev,
    BankUp,
    BankDown,
    Pick(u8),
    VarA,
    VarB,
    VarToggle,
    /// The editor chose (bank or song, switch).
    Goto(u16, u16),
}

impl Cmd {
    pub fn encode(&self) -> u32 {
        let (k, a) = match *self {
            Cmd::Program(n) => (1, n & 0xff_ffff),
            Cmd::Next => (2, 0),
            Cmd::Prev => (3, 0),
            Cmd::SongNext => (4, 0),
            Cmd::SongPrev => (5, 0),
            Cmd::BankUp => (6, 0),
            Cmd::BankDown => (7, 0),
            Cmd::Pick(p) => (8, p as u32),
            Cmd::VarA => (9, 0),
            Cmd::VarB => (10, 0),
            Cmd::VarToggle => (11, 0),
            Cmd::Goto(b, s) => (12, (b as u32) << 12 | (s as u32 & 0xfff)),
        };
        k << 24 | a
    }

    pub fn decode(v: u32) -> Option<Cmd> {
        let a = v & 0xff_ffff;
        Some(match v >> 24 {
            1 => Cmd::Program(a),
            2 => Cmd::Next,
            3 => Cmd::Prev,
            4 => Cmd::SongNext,
            5 => Cmd::SongPrev,
            6 => Cmd::BankUp,
            7 => Cmd::BankDown,
            8 => Cmd::Pick(a as u8),
            9 => Cmd::VarA,
            10 => Cmd::VarB,
            11 => Cmd::VarToggle,
            12 => Cmd::Goto((a >> 12) as u16, (a & 0xfff) as u16),
            _ => return None,
        })
    }
}

/// What one MIDI event does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    /// Set a parameter (plain value).
    Param(usize, f32),
    Cmd(Cmd),
    /// The live volume, 0..1.
    Volume(f32),
    Tap,
    Stage,
    /// A controller arrived while learning (source, channel 1..16).
    Learned(Src, u8),
}

/// The audio thread's MIDI state: bank select and the switches' states.
#[derive(Clone, Copy, Debug)]
pub struct Handler {
    msb: u8,
    lsb: u8,
    /// CC 32 was seen (the board sends both halves of the bank).
    lsb_seen: bool,
    /// The last value of each mapping's controller (for presses).
    last: [f32; MAX_MAPS],
}

impl Default for Handler {
    fn default() -> Handler {
        Handler {
            msb: 0,
            lsb: 0,
            lsb_seen: false,
            last: [0.0; MAX_MAPS],
        }
    }
}

impl Handler {
    /// One event. `get` reads a parameter's plain value (to flip a
    /// switch), `wah` is the parameter WAH moves (the first HOWL pedal's
    /// knob, if any), `learning` whether a learn waits for a controller.
    pub fn handle(
        &mut self,
        rt: &Rt,
        n: &Note,
        get: &dyn Fn(usize) -> f32,
        wah: Option<usize>,
        learning: bool,
        out: &mut dyn FnMut(Act),
    ) {
        let ch = n.channel + 1;
        if rt.channel > 0 && ch != rt.channel {
            return;
        }
        let (src, v) = match n.kind {
            NoteKind::Cc(c, v) => (Src::Cc(c), v),
            NoteKind::On { key, velocity } => (Src::Note(key), velocity.max(1.0 / 127.0)),
            NoteKind::Off { key, .. } => (Src::Note(key), 0.0),
            NoteKind::Program(p) => {
                if rt.pc && !learning {
                    let bank = if !rt.bank_select {
                        0
                    } else if self.lsb_seen {
                        self.msb as u32 * 128 + self.lsb as u32
                    } else {
                        self.msb as u32
                    };
                    out(Act::Cmd(Cmd::Program(bank * 128 + p as u32)));
                }
                return;
            }
            _ => return,
        };
        if learning {
            // A note off or a controller let go does not teach.
            if v > 0.0 || matches!(src, Src::Cc(_)) {
                out(Act::Learned(src, ch));
            }
            return;
        }
        if rt.bank_select {
            match src {
                Src::Cc(0) if !rt.uses_cc(0) => {
                    self.msb = (v * 127.0).round() as u8;
                    return;
                }
                Src::Cc(32) if !rt.uses_cc(32) => {
                    self.lsb = (v * 127.0).round() as u8;
                    self.lsb_seen = true;
                    return;
                }
                _ => {}
            }
        }
        for (i, e) in rt.ents.iter().enumerate() {
            let Some(e) = e else { break };
            if e.src != src || (e.ch > 0 && e.ch != ch) {
                continue;
            }
            let was = self.last[i];
            self.last[i] = v;
            let press = v >= 0.5 && was < 0.5 || (e.mode == Mode::Toggle && v >= 0.5);
            let range = |x: f32| e.lo + (e.hi - e.lo) * e.curve.apply(x);
            let switch = |param: usize, out: &mut dyn FnMut(Act)| {
                let on = get(param) >= 0.5;
                let want = match e.mode {
                    Mode::Toggle => {
                        if v < 0.5 {
                            return;
                        }
                        !on
                    }
                    Mode::Value | Mode::Momentary => v >= 0.5,
                };
                if want != on {
                    out(Act::Param(param, if want { 1.0 } else { 0.0 }));
                }
            };
            match e.target {
                Target::Param(p) if !is_switch(p) => {
                    out(Act::Param(p, PARAMS[p].from_normalized(range(v))));
                }
                Target::Param(p) => switch(p, out),
                Target::Slot(s) => switch(slot_base(s) + S_ON, out),
                Target::Tuner => switch(TUNER, out),
                Target::Wah => {
                    if let Some(p) = wah {
                        out(Act::Param(p, PARAMS[p].from_normalized(range(v))));
                    }
                }
                Target::Volume => out(Act::Volume(range(v))),
                // The rest act on a press.
                _ if !press => {}
                Target::Tap => out(Act::Tap),
                Target::Stage => out(Act::Stage),
                Target::Next => out(Act::Cmd(Cmd::Next)),
                Target::Prev => out(Act::Cmd(Cmd::Prev)),
                Target::SongNext => out(Act::Cmd(Cmd::SongNext)),
                Target::SongPrev => out(Act::Cmd(Cmd::SongPrev)),
                Target::BankUp => out(Act::Cmd(Cmd::BankUp)),
                Target::BankDown => out(Act::Cmd(Cmd::BankDown)),
                Target::Pick(k) => out(Act::Cmd(Cmd::Pick(k))),
                Target::VarA => out(Act::Cmd(Cmd::VarA)),
                Target::VarB => out(Act::Cmd(Cmd::VarB)),
                Target::VarToggle => out(Act::Cmd(Cmd::VarToggle)),
            }
        }
    }
}

/// Tap tempo from the times of the taps (seconds): the mean of the last
/// three intervals that are 0.2 s to 2 s long (30 to 300 bpm); a longer
/// gap starts a new count.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tapper {
    times: [f64; 4],
    n: usize,
}

impl Tapper {
    /// A tap at `t` seconds; the tempo once two taps are in.
    pub fn tap(&mut self, t: f64) -> Option<f64> {
        if self.n > 0 && t - self.times[(self.n - 1) % 4] > 2.0 {
            self.n = 0;
        }
        self.times[self.n % 4] = t;
        self.n += 1;
        if self.n < 2 {
            return None;
        }
        let k = (self.n - 1).min(3);
        let first = self.times[(self.n - 1 - k) % 4];
        let dt = (t - first) / k as f64;
        (0.2..=2.0).contains(&dt).then_some(60.0 / dt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(kind: NoteKind, ch: u8) -> Note {
        Note {
            offset: 0,
            kind,
            channel: ch,
        }
    }

    fn run(rt: &Rt, h: &mut Handler, n: Note, values: &[f32]) -> Vec<Act> {
        let mut out = Vec::new();
        let get = |i: usize| values[i];
        h.handle(rt, &n, &get, Some(slot_base(0) + S_A), false, &mut |a| {
            out.push(a)
        });
        out
    }

    fn defaults() -> Vec<f32> {
        PARAMS.iter().map(|p| p.default).collect()
    }

    #[test]
    fn program_change_with_bank_select() {
        let rt = Rt::build(&profile("fcb1010").unwrap().settings(), "");
        let mut h = Handler::default();
        let v = defaults();
        assert_eq!(
            run(&rt, &mut h, note(NoteKind::Program(23), 0), &v),
            vec![Act::Cmd(Cmd::Program(23))]
        );
        // CC 0 = 1 (bank 1): program 5 is 128 + 5.
        assert!(run(&rt, &mut h, note(NoteKind::Cc(0, 1.0 / 127.0), 0), &v).is_empty());
        assert_eq!(
            run(&rt, &mut h, note(NoteKind::Program(5), 0), &v),
            vec![Act::Cmd(Cmd::Program(128 + 5))]
        );
        // A board that sends both halves: CC 0 = 1, CC 32 = 2 is bank 130.
        assert!(run(&rt, &mut h, note(NoteKind::Cc(32, 2.0 / 127.0), 0), &v).is_empty());
        assert_eq!(
            run(&rt, &mut h, note(NoteKind::Program(5), 0), &v),
            vec![Act::Cmd(Cmd::Program(130 * 128 + 5))]
        );
        // Off: no program change.
        let mut s = profile("fcb1010").unwrap().settings();
        s.pc = false;
        let rt = Rt::build(&s, "");
        assert!(run(&rt, &mut h, note(NoteKind::Program(5), 0), &v).is_empty());
    }

    #[test]
    fn fcb1010_pedals_move_wah_and_volume() {
        let rt = Rt::build(&profile("fcb1010").unwrap().settings(), "");
        let mut h = Handler::default();
        let v = defaults();
        let wah = slot_base(0) + S_A;
        let a = run(&rt, &mut h, note(NoteKind::Cc(27, 1.0), 0), &v);
        assert_eq!(a, vec![Act::Param(wah, PARAMS[wah].max)]);
        let a = run(&rt, &mut h, note(NoteKind::Cc(7, 0.5), 0), &v);
        // The volume's slow curve: half way is a quarter.
        assert_eq!(a, vec![Act::Volume(0.25)]);
    }

    #[test]
    fn switch_modes_toggle_value_momentary() {
        let s = Settings {
            maps: vec![
                cc(80, Target::Slot(0)),
                cc(81, Target::Slot(1)).mode(Mode::Value),
                cc(82, Target::Param(DLY_ON)).mode(Mode::Momentary),
            ],
            ..Settings::default()
        };
        let rt = Rt::build(&s, "");
        let mut h = Handler::default();
        let mut v = defaults();
        let on0 = slot_base(0) + S_ON;
        v[on0] = 0.0;
        // Toggle: a press flips, the release does nothing.
        assert_eq!(
            run(&rt, &mut h, note(NoteKind::Cc(80, 1.0), 0), &v),
            vec![Act::Param(on0, 1.0)]
        );
        v[on0] = 1.0;
        assert!(run(&rt, &mut h, note(NoteKind::Cc(80, 0.0), 0), &v).is_empty());
        assert_eq!(
            run(&rt, &mut h, note(NoteKind::Cc(80, 1.0), 0), &v),
            vec![Act::Param(on0, 0.0)]
        );
        // Value: 127 on, 0 off.
        let on1 = slot_base(1) + S_ON;
        v[on1] = 0.0;
        assert_eq!(
            run(&rt, &mut h, note(NoteKind::Cc(81, 1.0), 0), &v),
            vec![Act::Param(on1, 1.0)]
        );
        v[on1] = 1.0;
        assert_eq!(
            run(&rt, &mut h, note(NoteKind::Cc(81, 0.0), 0), &v),
            vec![Act::Param(on1, 0.0)]
        );
        // Momentary: on while held.
        v[DLY_ON] = 0.0;
        assert_eq!(
            run(&rt, &mut h, note(NoteKind::Cc(82, 1.0), 0), &v),
            vec![Act::Param(DLY_ON, 1.0)]
        );
    }

    #[test]
    fn knob_ranges_and_curves() {
        let mut s = Settings::default();
        let mut m = cc(11, Target::Param(GAIN));
        m.lo = 0.8;
        m.hi = 0.2; // backwards
        m.curve = Curve::Fast;
        s.maps = vec![m];
        let rt = Rt::build(&s, "");
        let mut h = Handler::default();
        let v = defaults();
        let a = run(&rt, &mut h, note(NoteKind::Cc(11, 0.0), 0), &v);
        assert_eq!(a, vec![Act::Param(GAIN, PARAMS[GAIN].from_normalized(0.8))]);
        let a = run(&rt, &mut h, note(NoteKind::Cc(11, 0.5), 0), &v);
        let want = 0.8 + (0.2 - 0.8) * 0.75;
        assert_eq!(
            a,
            vec![Act::Param(GAIN, PARAMS[GAIN].from_normalized(want))]
        );
    }

    #[test]
    fn actions_fire_on_a_press_only() {
        let s = profile("generic10").unwrap().settings();
        let rt = Rt::build(&s, "");
        let mut h = Handler::default();
        let v = defaults();
        assert_eq!(
            run(&rt, &mut h, note(NoteKind::Cc(85, 1.0), 0), &v),
            vec![Act::Tap]
        );
        assert!(run(&rt, &mut h, note(NoteKind::Cc(85, 0.0), 0), &v).is_empty());
        assert_eq!(
            run(&rt, &mut h, note(NoteKind::Cc(89, 1.0), 0), &v),
            vec![Act::Cmd(Cmd::BankUp)]
        );
        assert_eq!(
            run(&rt, &mut h, note(NoteKind::Cc(87, 1.0), 0), &v),
            vec![Act::Stage]
        );
    }

    #[test]
    fn channel_filter_and_learn() {
        let mut s = profile("fcb1010").unwrap().settings();
        s.channel = 2;
        let rt = Rt::build(&s, "");
        let mut h = Handler::default();
        let v = defaults();
        assert!(run(&rt, &mut h, note(NoteKind::Cc(27, 1.0), 0), &v).is_empty());
        assert_eq!(
            run(&rt, &mut h, note(NoteKind::Cc(27, 1.0), 1), &v).len(),
            1
        );
        // Learning: the controller is reported, nothing moves.
        let mut out = Vec::new();
        h.handle(
            &rt,
            &note(NoteKind::Cc(27, 1.0), 1),
            &|i| v[i],
            None,
            true,
            &mut |a| out.push(a),
        );
        assert_eq!(out, vec![Act::Learned(Src::Cc(27), 2)]);
    }

    #[test]
    fn learn_replaces_and_preset_mappings_win() {
        let mut s = Settings::default();
        s.learn(Src::Cc(20), 1, Target::Tap, "");
        s.learn(Src::Cc(21), 1, Target::Tap, "");
        assert_eq!(s.maps.len(), 1, "a new learn of the same target replaces");
        assert_eq!(s.maps[0].src, Src::Cc(21));
        s.learn(Src::Cc(21), 1, Target::Tuner, "Metal Z");
        let force = s.in_force("Metal Z");
        assert_eq!(force.len(), 1);
        assert_eq!(force[0].target, Target::Tuner);
        assert_eq!(s.in_force("Void")[0].target, Target::Tap);
        s.forget(Target::Tuner, "Metal Z");
        assert_eq!(s.in_force("Metal Z")[0].target, Target::Tap);
    }

    #[test]
    fn settings_round_trip_for_every_profile() {
        for p in PROFILES {
            let mut s = p.settings();
            s.channel = 3;
            if let Some(m) = s.maps.first_mut() {
                m.preset = "Metal Z".into();
                if m.target.continuous() {
                    m.lo = 0.1;
                    m.hi = 0.9;
                }
            }
            let text = s.write();
            assert_eq!(Settings::parse(&text), s, "{}\n{text}", p.id);
        }
        for t in NAMES.iter().map(|(_, t)| *t).chain([
            Target::Pick(9),
            Target::Param(GAIN),
            Target::Param(slot_base(2) + S_B),
        ]) {
            assert_eq!(Target::from_key(&t.key()), Some(t), "{t:?}");
        }
    }

    #[test]
    fn commands_encode_and_decode() {
        for c in [
            Cmd::Program(128 * 128 * 3 + 99),
            Cmd::Next,
            Cmd::Pick(9),
            Cmd::Goto(47, 9),
            Cmd::VarToggle,
        ] {
            assert_eq!(Cmd::decode(c.encode()), Some(c));
        }
    }

    #[test]
    fn tap_tempo() {
        let mut t = Tapper::default();
        assert_eq!(t.tap(10.0), None);
        let b = t.tap(10.5).unwrap();
        assert!((b - 120.0).abs() < 1e-6);
        t.tap(11.0);
        let b = t.tap(11.5).unwrap();
        assert!((b - 120.0).abs() < 1e-6);
        // A long gap starts over.
        assert_eq!(t.tap(20.0), None);
        assert!((t.tap(20.4).unwrap() - 150.0).abs() < 1e-6);
    }
}
