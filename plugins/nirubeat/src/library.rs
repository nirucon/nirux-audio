//! The pattern library: grooves that load into the pattern slots without
//! touching the sounds. A kit (a preset) is sounds only since 0.7
//! (`Plugin::presets_load_data` is false); its patterns are here instead,
//! with the genre packs (`packs`) and the user's own files.
//!
//! A set is up to eight patterns (A to H). LOAD ALL replaces every slot
//! (slots the set leaves empty become empty) and sets Swing and Humanize
//! to the set's; a letter loads that one pattern into the slot the Pattern
//! buttons show. Nothing else changes: no sound, no song chain.
//!
//! User files live in `~/.local/share/nirux-audio/nirubeat-patterns/` (or
//! under `$XDG_DATA_HOME`), one set per `.nbpat` file:
//!
//! ```text
//! # NIRUBEAT patterns
//! name = "Doom crawl"
//! patterns = "all"
//! swing = 0
//! humanize = 20
//!
//! [A]
//! length = 16
//! resolution = "1/16"
//! kick = X . . .  . . . .  x . . .  . . . .
//! ```
//!
//! One token per step: `.` a rest, `x` a hit, `X` an accent, followed by
//! `?` (50 %), `:` (75 %) or `;` (25 %) and `f` (a flam), `2` or `3` (a
//! ratchet). A file is never overwritten: a name that exists gets `-2`,
//! `-3` and so on.
use crate::params::*;
use crate::seq::{self, PATTERN_COUNT, PLANES, RES_NAMES};
use crate::{packs, FACTORY};
use niruaudio::shared::{Gesture, Shared};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// The file extension of a pattern file.
pub const EXT: &str = "nbpat";
/// The library folder under `~/.local/share/nirux-audio/`.
pub const LIBRARY: &str = "nirubeat-patterns";

/// The key of each voice in a pattern file (the parameter keys' prefix).
pub const VOICE_KEYS: [&str; VOICES] = [
    "kick",
    "war",
    "snare",
    "clap",
    "tom_low",
    "tom_high",
    "frame",
    "hat_closed",
    "hat_open",
    "metal",
    "chain",
    "gong",
];

/// One pattern: its header word and the six step planes of every voice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PatData {
    pub header: u32,
    pub lanes: [[u32; PLANES]; VOICES],
}

impl PatData {
    pub fn read(shared: &Shared, p: usize) -> PatData {
        let mut d = PatData {
            header: shared.data_get(seq::HEADER_BASE + p % PATTERN_COUNT),
            ..Default::default()
        };
        for (v, lane) in d.lanes.iter_mut().enumerate() {
            *lane = seq::Lane::read(shared, p, v).0;
        }
        d
    }

    pub fn write(&self, shared: &Shared, p: usize) {
        shared.data_set(seq::HEADER_BASE + p % PATTERN_COUNT, self.header);
        for (v, lane) in self.lanes.iter().enumerate() {
            seq::Lane(*lane).write(shared, p, v);
        }
    }

    /// No step is on.
    pub fn is_empty(&self) -> bool {
        self.lanes.iter().all(|l| l[0] == 0)
    }

    pub fn len(&self) -> usize {
        seq::decode_header(self.header).0
    }

    /// From step text (`seq::parse_lane`), as the kits and packs write it.
    pub fn from_text(len: usize, res: usize, lanes: &[(usize, &str)]) -> PatData {
        let mut d = PatData {
            header: seq::encode_header(len, res),
            ..Default::default()
        };
        for (v, text) in lanes {
            d.lanes[*v % VOICES] = seq::parse_lane(text).0 .0;
        }
        d
    }
}

/// Where a set comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Kits = 0,
    Packs = 1,
    User = 2,
}

pub const SOURCES: [Source; 3] = [Source::Kits, Source::Packs, Source::User];

impl Source {
    pub fn from_index(i: usize) -> Source {
        SOURCES[i.min(2)]
    }
    pub fn name(self) -> &'static str {
        match self {
            Source::Kits => "KITS",
            Source::Packs => "GENRE PACKS",
            Source::User => "MY PATTERNS",
        }
    }
}

/// A set of patterns, A to H.
#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    pub name: String,
    /// A short line for the list (a tempo, a meter).
    pub info: String,
    pub swing: Option<f32>,
    pub humanize: Option<f32>,
    pub pats: [Option<PatData>; PATTERN_COUNT],
    /// A file of one pattern (saved with SAVE PATTERN): no LOAD ALL.
    pub one: bool,
    pub path: Option<PathBuf>,
}

impl Set {
    pub fn empty(name: &str) -> Set {
        Set {
            name: name.to_string(),
            info: String::new(),
            swing: None,
            humanize: None,
            pats: [None; PATTERN_COUNT],
            one: false,
            path: None,
        }
    }

    /// Bit p: the set has pattern p.
    pub fn mask(&self) -> u8 {
        (0..PATTERN_COUNT)
            .filter(|&p| self.pats[p].is_some())
            .fold(0, |m, p| m | 1 << p)
    }

    pub fn count(&self) -> usize {
        self.mask().count_ones() as usize
    }

    /// A number that changes when the set does (for the displays).
    pub fn ident(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for b in self.name.bytes().chain(self.info.bytes()) {
            h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
        h ^ (self.mask() as u64) << 56 ^ (self.one as u64) << 55
    }
}

// ------------------------------------------------------------ factory

/// The words of a preset's `data` hex.
fn words(hex: &str) -> Vec<u32> {
    hex.trim()
        .as_bytes()
        .chunks(8)
        .map(|c| {
            std::str::from_utf8(c)
                .ok()
                .and_then(|c| u32::from_str_radix(c, 16).ok())
                .unwrap_or(0)
        })
        .collect()
}

fn pattern_of(w: &[u32], p: usize) -> PatData {
    let at = |i: usize| w.get(i).copied().unwrap_or(0);
    let mut d = PatData {
        header: at(seq::HEADER_BASE + p),
        ..Default::default()
    };
    for (v, lane) in d.lanes.iter_mut().enumerate() {
        for (k, x) in lane.iter_mut().enumerate() {
            *x = at(seq::plane_word(p, v, k));
        }
    }
    d
}

/// "(80 to 100 BPM)" at the end of a kit's comment, as "80 to 100 BPM".
fn tempo_of(text: &str) -> String {
    let first = text.lines().next().unwrap_or("");
    match (first.rfind('('), first.rfind(')')) {
        (Some(a), Some(b)) if b > a && first[a..b].contains("BPM") => first[a + 1..b].to_string(),
        _ => String::new(),
    }
}

/// The patterns every factory kit carries, in the kits' order.
pub fn kit_sets() -> &'static [Set] {
    static K: OnceLock<Vec<Set>> = OnceLock::new();
    K.get_or_init(|| {
        FACTORY
            .iter()
            .map(|t| {
                let p = niruaudio::preset::parse_preset(&PARAMS, t, true);
                let w = words(p.data.as_deref().unwrap_or(""));
                let mut s = Set::empty(&p.name);
                for (k, slot) in s.pats.iter_mut().enumerate() {
                    let d = pattern_of(&w, k);
                    if !d.is_empty() {
                        *slot = Some(d);
                    }
                }
                s.info = tempo_of(t);
                s.swing = Some(p.values[SWING]);
                s.humanize = Some(p.values[HUMANIZE]);
                s
            })
            .collect()
    })
}

/// The genre packs.
pub fn pack_sets() -> &'static [Set] {
    static P: OnceLock<Vec<Set>> = OnceLock::new();
    P.get_or_init(|| {
        packs::PACKS
            .iter()
            .map(|pk| {
                let mut s = Set::empty(pk.name);
                s.info = pk.info.to_string();
                s.swing = Some(pk.swing);
                s.humanize = Some(pk.humanize);
                for p in pk.patterns {
                    s.pats[p.slot % PATTERN_COUNT] =
                        Some(PatData::from_text(p.len, p.res, p.lanes));
                }
                s
            })
            .collect()
    })
}

// --------------------------------------------------------------- user

static USER: Mutex<Vec<Set>> = Mutex::new(Vec::new());
static GEN: AtomicU64 = AtomicU64::new(1);
/// A folder used instead of the library folder (tests).
static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The folder of the user's pattern files.
pub fn dir() -> Option<PathBuf> {
    if let Some(d) = DIR.lock().ok().and_then(|d| d.clone()) {
        return Some(d);
    }
    niruaudio::files::library_dir(LIBRARY)
}

/// Use `d` instead of the library folder (tests and pictures).
pub fn set_dir(d: Option<PathBuf>) {
    if let Ok(mut x) = DIR.lock() {
        *x = d;
    }
    rescan();
}

/// Bumped whenever the user's list changes.
pub fn generation() -> u64 {
    GEN.load(Ordering::Relaxed)
}

/// Read the user's folder again.
pub fn rescan() {
    let list = dir().map(|d| scan(&d)).unwrap_or_default();
    if let Ok(mut u) = USER.lock() {
        if *u != list {
            *u = list;
            GEN.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Every pattern file in `dir`, sorted by name (files that do not parse
/// are left out).
pub fn scan(dir: &Path) -> Vec<Set> {
    let mut out: Vec<Set> = niruaudio::files::list(dir, &[EXT])
        .into_iter()
        .filter_map(|p| {
            let text = std::fs::read_to_string(&p).ok()?;
            let mut s = parse(&text)?;
            if !s.one {
                s.info = match s.swing.filter(|w| *w > 0.0) {
                    Some(w) => format!("{} patterns, swing {w:.0} %", s.count()),
                    None => format!("{} patterns", s.count()),
                };
            }
            s.path = Some(p);
            Some(s)
        })
        .collect();
    out.sort_by_key(|s| s.name.to_lowercase());
    out
}

// ------------------------------------------------------------- access

pub fn count(src: Source) -> usize {
    match src {
        Source::Kits => kit_sets().len(),
        Source::Packs => pack_sets().len(),
        Source::User => USER.lock().map(|u| u.len()).unwrap_or(0),
    }
}

/// Set `i` of `src`, given to `f`.
pub fn with_set<R>(src: Source, i: usize, f: impl FnOnce(&Set) -> R) -> Option<R> {
    match src {
        Source::Kits => kit_sets().get(i).map(f),
        Source::Packs => pack_sets().get(i).map(f),
        Source::User => USER.lock().ok().and_then(|u| u.get(i).map(f)),
    }
}

// --------------------------------------------------------------- load

/// Replace patterns A to H with the set's (empty where it has none) and
/// set Swing and Humanize to the set's. Sounds stay as they are.
pub fn load_all(shared: &Shared, set: &Set) {
    for (p, d) in set.pats.iter().enumerate() {
        d.unwrap_or_default().write(shared, p);
    }
    for (param, v) in [(SWING, set.swing), (HUMANIZE, set.humanize)] {
        if let Some(v) = v {
            if shared.get(param) != PARAMS[param].sanitize(v) {
                shared.edit(param, v, Gesture::Single);
            }
        }
    }
    shared.set_status(&format!("Loaded {}: patterns A to H", set.name));
}

/// Load pattern `from` of the set into slot `to`.
pub fn load_one(shared: &Shared, set: &Set, from: usize, to: usize) -> bool {
    let Some(d) = set.pats.get(from).copied().flatten() else {
        return false;
    };
    d.write(shared, to);
    shared.set_status(&format!(
        "Loaded {} {} into pattern {}",
        set.name,
        PATTERNS[from % PATTERN_COUNT],
        PATTERNS[to % PATTERN_COUNT]
    ));
    true
}

// --------------------------------------------------------- the format

fn token(st: seq::Step) -> String {
    if !st.on {
        return ".".into();
    }
    let mut t = String::from(if st.accent { "X" } else { "x" });
    match st.prob {
        1 => t.push(':'),
        2 => t.push('?'),
        3 => t.push(';'),
        _ => {}
    }
    match st.ratchet {
        1 => t.push('f'),
        2 => t.push('2'),
        3 => t.push('3'),
        _ => {}
    }
    t
}

/// A lane as tokens, in groups of four.
pub fn lane_tokens(lane: &[u32; PLANES], len: usize) -> String {
    let l = seq::Lane(*lane);
    let mut out = String::new();
    for s in 0..len {
        if s > 0 {
            out.push_str(if s % 4 == 0 { "  " } else { " " });
        }
        out.push_str(&token(l.get(s)));
    }
    out
}

/// Tokens back to a lane (steps past 32 are dropped).
pub fn parse_tokens(text: &str) -> [u32; PLANES] {
    let mut lane = seq::Lane::default();
    for (s, t) in text.split_whitespace().take(seq::MAX_STEPS).enumerate() {
        let mut ch = t.chars();
        let mut st = seq::Step::default();
        match ch.next() {
            Some('x') | Some('o') => st.on = true,
            Some('X') | Some('O') => {
                st.on = true;
                st.accent = true;
            }
            _ => continue,
        }
        for c in ch {
            match c {
                ':' => st.prob = 1,
                '?' => st.prob = 2,
                ';' => st.prob = 3,
                'f' => st.ratchet = 1,
                '2' => st.ratchet = 2,
                '3' => st.ratchet = 3,
                _ => {}
            }
        }
        lane.set(s, st);
    }
    lane.0
}

fn quote(s: &str) -> String {
    let clean: String = s
        .chars()
        .filter(|c| !c.is_control() && *c != '"' && *c != '\\')
        .collect();
    format!("\"{clean}\"")
}

/// A set as a pattern file.
pub fn to_text(set: &Set) -> String {
    let mut out = String::from("# NIRUBEAT patterns (load them from the PATTERNS view)\n");
    out.push_str(&format!("name = {}\n", quote(&set.name)));
    out.push_str(&format!(
        "patterns = \"{}\"\n",
        if set.one { "one" } else { "all" }
    ));
    if let Some(s) = set.swing {
        out.push_str(&format!("swing = {s}\n"));
    }
    if let Some(h) = set.humanize {
        out.push_str(&format!("humanize = {h}\n"));
    }
    for (p, d) in set.pats.iter().enumerate() {
        let Some(d) = d else { continue };
        let (len, res) = seq::decode_header(d.header);
        out.push_str(&format!(
            "\n[{}]\nlength = {len}\nresolution = \"{}\"\n",
            PATTERNS[p], RES_NAMES[res]
        ));
        for (v, lane) in d.lanes.iter().enumerate() {
            if lane[0] != 0 {
                out.push_str(&format!("{} = {}\n", VOICE_KEYS[v], lane_tokens(lane, len)));
            }
        }
    }
    out
}

/// A pattern file back to a set (None when it holds no pattern).
pub fn parse(text: &str) -> Option<Set> {
    let mut set = Set::empty("");
    let mut cur: Option<usize> = None;
    let (mut len, mut res) = (16usize, 0usize);
    let mut lanes: Vec<(usize, [u32; PLANES])> = Vec::new();
    let flush = |set: &mut Set,
                 cur: Option<usize>,
                 len: usize,
                 res: usize,
                 lanes: &mut Vec<(usize, [u32; PLANES])>| {
        if let Some(p) = cur {
            let mut d = PatData {
                header: seq::encode_header(len, res),
                ..Default::default()
            };
            for (v, l) in lanes.drain(..) {
                d.lanes[v] = l;
            }
            set.pats[p] = Some(d);
        }
    };
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if let Some(sec) = l.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            flush(&mut set, cur, len, res, &mut lanes);
            cur = PATTERNS
                .iter()
                .position(|p| p.eq_ignore_ascii_case(sec.trim()));
            len = 16;
            res = 0;
            continue;
        }
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        let unq = v.trim_matches('"');
        match (cur.is_some(), k) {
            (false, "name") => set.name = unq.to_string(),
            (false, "patterns") => set.one = unq == "one",
            (false, "swing") => set.swing = unq.parse::<f32>().ok().map(|x| x.clamp(0.0, 100.0)),
            (false, "humanize") => {
                set.humanize = unq.parse::<f32>().ok().map(|x| x.clamp(0.0, 100.0))
            }
            (true, "length") => len = unq.parse::<usize>().unwrap_or(16).clamp(1, seq::MAX_STEPS),
            (true, "resolution") => res = RES_NAMES.iter().position(|r| *r == unq).unwrap_or(0),
            (true, key) => {
                if let Some(vi) = VOICE_KEYS.iter().position(|x| *x == key) {
                    let mut lane = parse_tokens(unq);
                    // Steps past the length are not part of the pattern.
                    let keep = if len >= 32 {
                        u32::MAX
                    } else {
                        (1u32 << len) - 1
                    };
                    for w in lane.iter_mut() {
                        *w &= keep;
                    }
                    lanes.push((vi, lane));
                }
            }
            _ => {}
        }
    }
    flush(&mut set, cur, len, res, &mut lanes);
    if set.mask() == 0 {
        return None;
    }
    if set.name.trim().is_empty() {
        set.name = "Untitled".into();
    }
    Some(set)
}

// --------------------------------------------------------------- save

/// What SAVE writes: one pattern (its slot), or every filled pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Save {
    One(usize),
    All,
}

/// Lower case letters and digits joined by '-'.
pub fn file_stem(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "patterns".into()
    } else {
        out
    }
}

/// The set SAVE would write from the current patterns.
pub fn current_set(shared: &Shared, name: &str, what: Save) -> Set {
    let mut set = Set::empty(name.trim());
    match what {
        Save::One(p) => {
            let p = p % PATTERN_COUNT;
            set.pats[p] = Some(PatData::read(shared, p));
            set.one = true;
        }
        Save::All => {
            for (p, slot) in set.pats.iter_mut().enumerate() {
                let d = PatData::read(shared, p);
                if !d.is_empty() {
                    *slot = Some(d);
                }
            }
            set.swing = Some(shared.get(SWING));
            set.humanize = Some(shared.get(HUMANIZE));
        }
    }
    set
}

/// Write the current patterns into `dir` as `name` (never overwriting a
/// file: `-2`, `-3` are added, and to the name too).
pub fn save_into(dir: &Path, shared: &Shared, name: &str, what: Save) -> Result<PathBuf, String> {
    let mut set = current_set(shared, name, what);
    if set.mask() == 0 {
        return Err("nothing to save, the patterns are empty".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let stem = file_stem(name);
    let mut path = dir.join(format!("{stem}.{EXT}"));
    let mut k = 2;
    while path.exists() && k < 1000 {
        path = dir.join(format!("{stem}-{k}.{EXT}"));
        k += 1;
    }
    if k > 2 {
        set.name = format!("{} {}", set.name, k - 1);
    }
    std::fs::write(&path, to_text(&set)).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Save into the library folder and say where in the LCD.
pub fn save(shared: &Shared, name: &str, what: Save) -> Option<PathBuf> {
    let Some(d) = dir() else {
        shared.set_status("Patterns: no home folder");
        return None;
    };
    let r = save_into(&d, shared, name, what);
    rescan();
    match r {
        Ok(p) => {
            shared.set_status(&format!("Patterns saved: {}", crate::midi::tilde(&p)));
            Some(p)
        }
        Err(e) => {
            shared.set_status(&format!("Patterns: {e}"));
            None
        }
    }
}

/// The text slot the name is typed into.
pub const NAME_SLOT: usize = crate::samples::NAME_SLOT;

/// SAVE: ask for a name in the LCD; `poll` saves once it is typed.
pub fn ask_name(shared: &Shared, what: Save) {
    shared.set_string(NAME_SLOT, "");
    let code = match what {
        Save::One(p) => 1 + p % PATTERN_COUNT,
        Save::All => 9,
    };
    shared.scope[crate::SC_LIB_SAVE].set(code as f32);
    let prompt = match what {
        Save::One(p) => format!("NAME FOR PATTERN {}", PATTERNS[p % PATTERN_COUNT]),
        Save::All => "NAME FOR ALL PATTERNS".into(),
    };
    shared.request_text(&prompt, NAME_SLOT);
}

/// Called every editor frame: saves when a name has been typed (Enter);
/// Escape leaves the slot empty and nothing is saved.
pub fn poll(shared: &Shared) {
    let code = shared.scope[crate::SC_LIB_SAVE].get();
    if code < 0.5 {
        return;
    }
    let name = shared.string(NAME_SLOT);
    if name.trim().is_empty() {
        return;
    }
    shared.scope[crate::SC_LIB_SAVE].set(0.0);
    shared.set_string(NAME_SLOT, "");
    let what = if code >= 8.5 {
        Save::All
    } else {
        Save::One(code as usize - 1)
    };
    save(shared, &name, what);
}
