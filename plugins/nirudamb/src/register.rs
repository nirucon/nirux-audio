//! REGISTER (0.23): a global transpose at note level with a ceiling and a
//! floor, so the whole instrument can sit lower without pitch shifting any
//! audio.
//!
//! * The register moves every note a channel plays (keys, chords, RITUAL's
//!   own notes) and the pitched PULSE voices, in semitones, octaves or
//!   scale steps. With KEY on a semitone register lands back in the key
//!   (snapped), octaves are exact and scale steps move degrees; with KEY
//!   off a scale step counts as an octave's share of the key mode's notes
//!   (seven steps of a seven-note mode are an octave).
//! * Every note then folds by octaves into the range from the floor to the
//!   ceiling (a note above the ceiling goes down an octave until it is
//!   inside, one below the floor up). The range is at least an octave.
//! * RITUAL may sink the register through its arc (`sink_steps`) and
//!   DESCENT may lower it in scale steps (`descent_steps`).
//! * A patch follows the app's default (`Defaults`, from the app's SETUP,
//!   kept in `register.conf` in the config folder and shared with the
//!   plugin) unless it has its own (`REG_OWN`).
//!
//! Recorded audio (the Input source, the loopers, Resample) and a Sample
//! channel in Fixed mode are not moved: they have no notes.
use crate::damb::scope;
use crate::params::*;
use niruaudio::shared::Shared;

/// The app's default register as shipped: chosen from the factory
/// measurement (NOTES.md, "REGISTER"): a little lower and a lower ceiling.
pub const DEF_AMOUNT: i32 = -3;
pub const DEF_UNIT: usize = 0;
pub const DEF_CEIL: u8 = 60;
pub const DEF_FLOOR: u8 = 24;

/// The default register, ceiling and floor every patch without its own
/// follows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Defaults {
    /// In `unit`s.
    pub amount: i32,
    /// `REG_UNITS` index.
    pub unit: usize,
    pub ceil: u8,
    pub floor: u8,
}

impl Defaults {
    pub const BUILTIN: Defaults = Defaults {
        amount: DEF_AMOUNT,
        unit: DEF_UNIT,
        ceil: DEF_CEIL,
        floor: DEF_FLOOR,
    };
    /// 0.22's behaviour: nothing moves.
    pub const NEUTRAL: Defaults = Defaults {
        amount: 0,
        unit: 0,
        ceil: 127,
        floor: 0,
    };

    /// Kept in range: amount within the unit's reach, ceiling at least an
    /// octave above the floor.
    pub fn sane(self) -> Defaults {
        let unit = self.unit.min(REG_UNITS.len() - 1);
        let reach = if unit == 1 { 2 } else { 24 };
        let floor = self.floor.min(60);
        let ceil = self.ceil.clamp(floor.saturating_add(12).max(36), 127);
        Defaults {
            amount: self.amount.clamp(-reach, reach),
            unit,
            ceil,
            floor,
        }
    }

    /// From the scope slots (the engine reads them each block).
    pub fn from_scope(sc: &[niruaudio::shared::AtomicF32]) -> Defaults {
        if sc.len() < scope::END {
            return Defaults::BUILTIN;
        }
        Defaults {
            amount: sc[scope::REG_DEF_AMOUNT].get().round() as i32,
            unit: sc[scope::REG_DEF_UNIT].get().max(0.0) as usize,
            ceil: sc[scope::REG_DEF_CEIL].get().clamp(0.0, 127.0) as u8,
            floor: sc[scope::REG_DEF_FLOOR].get().clamp(0.0, 127.0) as u8,
        }
        .sane()
    }

    pub fn to_scope(self, sc: &[niruaudio::shared::AtomicF32]) {
        if sc.len() < scope::END {
            return;
        }
        let d = self.sane();
        sc[scope::REG_DEF_AMOUNT].set(d.amount as f32);
        sc[scope::REG_DEF_UNIT].set(d.unit as f32);
        sc[scope::REG_DEF_CEIL].set(d.ceil as f32);
        sc[scope::REG_DEF_FLOOR].set(d.floor as f32);
    }

    /// The text of `register.conf`.
    pub fn to_text(self) -> String {
        let d = self.sane();
        format!(
            "# NIRUDAMB default register: every patch without its own follows it\n\
             amount = {}\nunit = {}\nceiling = {}\nfloor = {}\n",
            d.amount,
            ["semitones", "octaves", "steps"][d.unit],
            crate::names::NOTE_NAMES[d.ceil as usize],
            crate::names::NOTE_NAMES[d.floor as usize],
        )
    }

    /// From `register.conf` (missing keys keep the built-in default).
    pub fn parse(text: &str) -> Defaults {
        let mut d = Defaults::BUILTIN;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.trim().trim_matches('"');
            match k.trim() {
                "amount" => {
                    if let Ok(x) = v.trim_start_matches('+').parse() {
                        d.amount = x;
                    }
                }
                "unit" => {
                    d.unit = match v.to_ascii_lowercase().as_str() {
                        "octaves" | "octave" => 1,
                        "steps" | "scale steps" => 2,
                        _ => 0,
                    }
                }
                "ceiling" => {
                    if let Some(n) = note_of(v) {
                        d.ceil = n;
                    }
                }
                "floor" => {
                    if let Some(n) = note_of(v) {
                        d.floor = n;
                    }
                }
                _ => {}
            }
        }
        d.sane()
    }
}

/// A note by name ("C4", "F#2") or number.
pub fn note_of(s: &str) -> Option<u8> {
    let s = s.trim();
    if let Ok(n) = s.parse::<u8>() {
        return (n <= 127).then_some(n);
    }
    crate::names::NOTE_NAMES
        .iter()
        .position(|n| n.eq_ignore_ascii_case(s))
        .map(|n| n as u8)
}

/// The register a patch plays in now (before RITUAL and DESCENT).
pub fn base(v: &[f32], def: Defaults) -> Defaults {
    if v[REG_OWN] < 0.5 {
        return def.sane();
    }
    Defaults {
        amount: v[REG_AMOUNT] as i32 - 24,
        unit: v[REG_UNIT] as usize,
        ceil: REG_CEIL_LO + v[REG_CEIL] as u8,
        floor: REG_FLOOR_LO + v[REG_FLOOR] as u8,
    }
    .sane()
}

/// The register as KEY applies it: semitones and scale steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shift {
    pub semis: i8,
    pub steps: i8,
}

/// Turn a register (`d`) plus `extra_steps` (RITUAL's sink and DESCENT,
/// negative is down) into semitones and steps for a scale of `len` notes
/// an octave, KEY on or off.
pub fn shift(d: Defaults, extra_steps: i32, key_on: bool, len: usize) -> Shift {
    let len = len.max(1) as i32;
    let (mut semis, mut steps) = match d.unit {
        1 => (d.amount * 12, 0),
        2 => (0, d.amount),
        _ => (d.amount, 0),
    };
    steps += extra_steps;
    if !key_on {
        // A scale step off the key: an octave's share of the mode.
        semis += (steps as f32 * 12.0 / len as f32).round() as i32;
        steps = 0;
    }
    Shift {
        semis: semis.clamp(-48, 48) as i8,
        steps: steps.clamp(-60, 60) as i8,
    }
}

/// Fold `n` by octaves into `floor..=ceil` (the range is an octave or
/// more, so every pitch class has a place in it).
pub fn fold(n: i32, floor: u8, ceil: u8) -> i32 {
    let (f, c) = (floor as i32, (ceil as i32).max(floor as i32 + 11));
    let mut n = n;
    while n > c {
        n -= 12;
    }
    while n < f {
        n += 12;
    }
    n
}

/// RITUAL's sink at arc position `u` (0..1, past 1 after the end): scale
/// steps down (0 or negative). `depth` steps at the end of the arc, more
/// and more as it goes; Arc sinks in its falling half; with "Fall and
/// Tide" only those two arcs sink.
pub fn sink_steps(depth: i32, every_arc: bool, arc: usize, u: f64) -> i32 {
    if depth <= 0 || (!every_arc && arc != 3 && arc != 4) {
        return 0;
    }
    let u = u.clamp(0.0, 1.0);
    let f = match arc {
        // Arc: down in the fall.
        1 => smooth((u - 0.5) / 0.5),
        _ => smooth(u),
    };
    -((depth as f64 * f).round() as i32)
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// DESCENT's register: steps down at `amount` (0..1) for a depth of
/// `depth` steps at 100 %, with a little hysteresis around each step so a
/// pedal resting near a boundary does not flutter the notes.
pub fn descent_steps(amount: f32, depth: i32, prev: i32) -> i32 {
    if depth <= 0 {
        return 0;
    }
    let x = amount.clamp(0.0, 1.0) * depth as f32;
    let p = -prev as f32;
    if (x - p).abs() < 0.65 && p <= depth as f32 {
        return prev;
    }
    -(x.round() as i32)
}

/// The register's live state on the audio thread.
#[derive(Clone, Copy, Debug, Default)]
pub struct Live {
    /// RITUAL's sink now (steps, 0 or negative), set on phrase lines.
    pub sink: i32,
    /// DESCENT's register now (steps, 0 or negative).
    pub desc: i32,
}

/// The defaults file.
pub fn conf_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("nirux-audio/nirudamb/register.conf"))
}

/// Whether the defaults file is used: not in tests, not with
/// `NIRUDAMB_DEFAULTS=builtin` (the audio gate pins the shipped default).
pub fn conf_used() -> bool {
    if cfg!(test) {
        return false;
    }
    std::env::var("NIRUDAMB_DEFAULTS")
        .map(|v| v != "builtin")
        .unwrap_or(true)
}

/// Write the defaults file (the app's SETUP, the KEY page's SET DEFAULT)
/// and the scope slots at once.
pub fn save_defaults(shared: &Shared, d: Defaults) -> bool {
    let d = d.sane();
    d.to_scope(&shared.scope);
    if !conf_used() {
        return true;
    }
    let Some(p) = conf_path() else {
        return false;
    };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, d.to_text()).is_ok() && std::fs::rename(&tmp, &p).is_ok()
}

/// The loader's watch on the defaults file: read at start and whenever it
/// changes (checked about once a second).
#[derive(Default)]
pub struct DefaultsWatch {
    polls: u32,
    seen: Option<(std::time::SystemTime, u64)>,
    started: bool,
}

/// Called from the loader thread's loop: puts the defaults into the scope
/// slots the engine reads.
pub fn poll_defaults(shared: &Shared, w: &mut DefaultsWatch) {
    w.polls = w.polls.wrapping_add(1);
    if w.started && w.polls % 25 != 0 {
        return;
    }
    w.started = true;
    if !conf_used() {
        return;
    }
    let Some(p) = conf_path() else {
        return;
    };
    let stamp = std::fs::metadata(&p)
        .ok()
        .and_then(|m| Some((m.modified().ok()?, m.len())));
    if stamp == w.seen {
        return;
    }
    w.seen = stamp;
    let d = match std::fs::read_to_string(&p) {
        Ok(t) => Defaults::parse(&t),
        Err(_) => Defaults::BUILTIN,
    };
    d.to_scope(&shared.scope);
}

/// "-3 ST", "-1 OCT", "+2 STEPS" for the displays.
pub fn amount_text(amount: i32, unit: usize) -> String {
    let u = match unit {
        1 => "OCT",
        2 => "STEPS",
        _ => "ST",
    };
    if amount == 0 {
        format!("0 {u}")
    } else {
        format!("{amount:+} {u}")
    }
}

/// Help lines for the F1 sheet.
pub fn help_lines(l: &mut Vec<String>) {
    l.push("#REGISTER (DARKER BY DEFAULT)".into());
    l.push("Register: notes up or down, in key with KEY on".into());
    l.push("Ceiling, Floor: notes fold in; Own off: SETUP's".into());
    l.push("RITUAL Sink and Descent Register lower the notes".into());
    l.push("RITUAL page: G register down (Shift up), U unit".into());
}
