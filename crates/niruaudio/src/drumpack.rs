//! NIRU-DS drum packs (`docs/DRUMPACK.md`, format v1.1), read from their
//! folders without opening the audio. One reader for every plugin and
//! NIRUDAW: NIRUSAMPLE plays one piece of a pack on a channel, NIRUDRUMS
//! plays a whole kit, NIRUDAW's KIT TO TRACKS, KIT OUTPUTS and DRUMMER
//! think in its pieces and keys, and `nirudaw pack-check DIR` says what a
//! pack holds.
//!
//! A pack is a folder of drum hits. What a file is comes from, in order:
//!
//! 1. kit maps (`*.sfz`, `*.csv`, at any depth): which key plays it;
//! 2. a MIDI note at the start of its name (`47_GreatFrame.wav`);
//! 3. a GROUP word in its name or its folders (`SNARE_01_Oak_DRY.wav`,
//!    `Kicks/Abyss28_v1_rr1.wav`);
//! 4. nothing: it is listed as a sound to assign.
//!
//! The names give each hit its piece (`GROUP_Name[_Variant]`), its
//! articulation (`Closed`, `Bell`), its velocity layer (`_v3`, or SOFT,
//! MEDIUM, HARD) and its take (`_rr2`). A variant (an all-capitals word
//! after the name, or the folder it sits in: `RAW/`, `WET/`) is the same
//! drum processed another way: a **character** a kit can switch between.
//! Folders named in a CSV's `Additional` column or ending in `Only`
//! (`RoomOnly/`, `CrushedOnly/`) hold **mic layers**: the same hits from
//! another mic position, played together with the close hit at their own
//! level, never trimmed.
//!
//! A pack without kit maps gets an AUTO KIT: its drums on General MIDI
//! keys and every other sound (drones, bells, field recordings) on extra
//! pads after the kit. `pack.toml` stays optional.
use crate::filebrowse::natural_cmp;
use std::path::{Path, PathBuf};

/// The format this module reads.
pub const FORMAT: &str = "NIRU-DS drum pack v1.1";

/// The longest choke fade (seconds) and the default.
pub const CHOKE_S: f32 = 0.03;

/// Audio files a pack plays.
pub const AUDIO_EXTS: [&str; 2] = ["wav", "flac"];

/// A mic layer's level when no kit map gives one (dB).
pub const MIC_DB: f32 = -12.0;

/// The name of the kit built from a pack without kit maps.
pub const AUTO_KIT: &str = "AUTO KIT";

/// What an articulation does to the hi-hat (and other pieces) when it
/// plays: closes it (chokes what rings), or rings (is choked).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HatRole {
    #[default]
    None,
    Closes,
    Rings,
}

/// One articulation a group knows: its name, the words that mean it, its
/// default key, its openness (hi-hat, for CC4) and what it does.
pub struct ArtKind {
    pub name: &'static str,
    pub words: &'static [&'static str],
    pub key: u8,
    pub open: Option<f32>,
    pub hat: HatRole,
}

const fn art(
    name: &'static str,
    words: &'static [&'static str],
    key: u8,
    open: Option<f32>,
    hat: HatRole,
) -> ArtKind {
    ArtKind {
        name,
        words,
        key,
        open,
        hat,
    }
}

/// A group: the words its folder or prefix may be, its FEEL role, the key
/// a single piece of it shows, its articulations, and whether it is a
/// cymbal (aftertouch chokes it).
pub struct GroupKind {
    pub name: &'static str,
    pub words: &'static [&'static str],
    pub role: &'static str,
    pub key: u8,
    pub arts: &'static [ArtKind],
    pub cymbal: bool,
}

use HatRole::{Closes, Rings};

/// The keyword table. Matching ignores case and anything but letters and
/// digits ("Half-Open", "half_open" and "HalfOpen" are the same).
pub static GROUPS: &[GroupKind] = &[
    GroupKind {
        name: "KICK",
        words: &["kick", "kicks", "bd", "bassdrum", "kickdrum", "bassdrums"],
        role: "kick",
        key: 36,
        arts: &[],
        cymbal: false,
    },
    GroupKind {
        name: "SNARE",
        words: &["snare", "snares", "sd", "sn"],
        role: "snare",
        key: 38,
        arts: &[
            art(
                "Center",
                &["center", "centre", "hit", "head"],
                38,
                None,
                HatRole::None,
            ),
            art(
                "SideStick",
                &["sidestick", "crossstick", "xstick", "stick"],
                37,
                None,
                HatRole::None,
            ),
            art("Rim", &["rim", "rimclick"], 60, None, HatRole::None),
            art("Rimshot", &["rimshot"], 40, None, HatRole::None),
            art("Edge", &["edge", "offcenter"], 61, None, HatRole::None),
            art("Flam", &["flam"], 62, None, HatRole::None),
            art("Roll", &["roll", "buzz", "press"], 63, None, HatRole::None),
        ],
        cymbal: false,
    },
    GroupKind {
        name: "HAT",
        words: &["hat", "hats", "hh", "hihat", "hihats", "hhat"],
        role: "hihat",
        key: 42,
        arts: &[
            art(
                "TightClosed",
                &["tightclosed", "tight", "superclosed"],
                64,
                Some(0.0),
                Closes,
            ),
            art(
                "Closed",
                &["closed", "closedtip", "tip", "close"],
                42,
                Some(0.15),
                Closes,
            ),
            art(
                "HalfClosed",
                &["halfclosed", "semiclosed", "loose"],
                65,
                Some(0.35),
                Closes,
            ),
            art(
                "Pedal",
                &["pedal", "foot", "chick", "pedalclosed"],
                44,
                None,
                Closes,
            ),
            art("HalfOpen", &["halfopen", "semiopen"], 66, Some(0.6), Rings),
            art(
                "Open",
                &["open", "openhat", "fullopen"],
                46,
                Some(1.0),
                Rings,
            ),
            art("FootSplash", &["footsplash", "splash"], 67, None, Rings),
            art("Shank", &["shank", "closedshank", "edge"], 68, None, Closes),
        ],
        cymbal: false,
    },
    GroupKind {
        name: "RIDE",
        words: &["ride", "rides", "rd"],
        role: "ride",
        key: 51,
        arts: &[
            art("Bow", &["bow", "ride", "tip"], 51, None, HatRole::None),
            art("Bell", &["bell", "cup"], 53, None, HatRole::None),
            art("Edge", &["edge", "shoulder"], 59, None, HatRole::None),
            art("Crash", &["crash", "crashed"], 74, None, HatRole::None),
            art("Choke", &["choke", "grab", "stop"], 69, None, HatRole::None),
        ],
        cymbal: true,
    },
    GroupKind {
        name: "CYM",
        words: &[
            "cym", "cyms", "cymbal", "cymbals", "crash", "crashes", "china", "chinas", "splash",
            "splashes", "stack", "fx",
        ],
        role: "cymbals",
        key: 49,
        arts: &[
            art("Crash", &["crash", "edge", "hit"], 49, None, HatRole::None),
            art("Bow", &["bow"], 71, None, HatRole::None),
            art("Bell", &["bell", "cup"], 72, None, HatRole::None),
            art(
                "Choke",
                &["choke", "grab", "stop", "choked"],
                70,
                None,
                HatRole::None,
            ),
        ],
        cymbal: true,
    },
    GroupKind {
        name: "TOM",
        words: &["tom", "toms", "tm", "floortom", "rack"],
        role: "toms",
        key: 45,
        arts: &[
            art(
                "Center",
                &["center", "centre", "hit"],
                45,
                None,
                HatRole::None,
            ),
            art("Rim", &["rim", "rimshot"], 73, None, HatRole::None),
        ],
        cymbal: false,
    },
    GroupKind {
        name: "AUX",
        words: &[
            "aux",
            "perc",
            "percussion",
            "fxperc",
            "rim",
            "rims",
            "clap",
            "claps",
        ],
        role: "perc",
        key: 60,
        arts: &[],
        cymbal: false,
    },
];

/// A plain group (FX, DRONE, BELL and anything unknown): one key, no
/// articulations, no role FEEL knows.
static PLAIN: GroupKind = GroupKind {
    name: "",
    words: &[],
    role: "perc",
    key: 60,
    arts: &[],
    cymbal: false,
};

/// Lower case letters and digits only.
pub fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The table entry of a group name ("HAT", "HiHat", "hh"); a plain group
/// (empty name) for unknown ones.
pub fn group_kind(group: &str) -> &'static GroupKind {
    let g = norm(group);
    if g == "fx" {
        // FX is its own plain group (not a cymbal).
        return &PLAIN;
    }
    GROUPS
        .iter()
        .find(|k| norm(k.name) == g || k.words.contains(&g.as_str()))
        .unwrap_or(&PLAIN)
}

/// Whether `group` is a word of the table (FX counts: it is a group of
/// its own, just a plain one).
pub fn is_group_word(group: &str) -> bool {
    !std::ptr::eq(group_kind(group), &PLAIN) || norm(group) == "fx"
}

/// Whether a group is a drum of the kit (in the table), not a plain sound.
pub fn is_drum_group(group: &str) -> bool {
    !std::ptr::eq(group_kind(group), &PLAIN)
}

/// The articulation of `group` a word names.
pub fn art_kind(group: &str, word: &str) -> Option<&'static ArtKind> {
    let w = norm(word);
    if w.is_empty() {
        return None;
    }
    group_kind(group)
        .arts
        .iter()
        .find(|a| norm(a.name) == w || a.words.contains(&w.as_str()))
}

// ---------------------------------------------------------------- GM

/// The group a General MIDI drum key stands for: a pack that puts a
/// sound on a key means it as that drum.
pub fn gm_group(key: u8) -> &'static GroupKind {
    let name = match key {
        35 | 36 => "KICK",
        37 | 38 | 40 => "SNARE",
        41 | 43 | 45 | 47 | 48 | 50 => "TOM",
        42 | 44 | 46 => "HAT",
        51 | 53 | 59 => "RIDE",
        49 | 52 | 55 | 57 => "CYM",
        _ => "AUX",
    };
    group_kind(name)
}

/// Whether a key is one of the General MIDI kit's (35 to 59).
pub fn is_gm_kit_key(key: u8) -> bool {
    (35..=59).contains(&key)
}

/// The General MIDI name of a drum key ("Kick", "Closed hat").
pub fn gm_name(key: u8) -> &'static str {
    match key {
        35 => "Kick 2",
        36 => "Kick",
        37 => "Side stick",
        38 => "Snare",
        39 => "Clap",
        40 => "Snare 2",
        41 => "Floor tom 2",
        42 => "Closed hat",
        43 => "Floor tom",
        44 => "Pedal hat",
        45 => "Low tom",
        46 => "Open hat",
        47 => "Mid tom",
        48 => "High tom",
        49 => "Crash",
        50 => "High tom 2",
        51 => "Ride",
        52 => "China",
        53 => "Ride bell",
        54 => "Tambourine",
        55 => "Splash",
        56 => "Cowbell",
        57 => "Crash 2",
        58 => "Vibraslap",
        59 => "Ride 2",
        _ => "",
    }
}

// ---------------------------------------------------------------- names

/// What a file name says.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct DrumName {
    /// As written (upper case of the group's first word, "HAT"), or the
    /// table's name when it came from a folder ("Kicks/" is KICK).
    pub group: String,
    /// The drum's own name ("FrozenLake"); empty for "HAT_Closed".
    pub name: String,
    /// A treatment or version ("RAW", "GATED"): an upper case word after
    /// the name, or the folder the file is in.
    pub variant: String,
    /// The articulation, by the table's name ("Closed"), or as written
    /// when the pack.toml names it.
    pub art: Option<String>,
    /// Velocity layer (v1 softest) and round robin take; None: one.
    pub layer: Option<u32>,
    pub take: Option<u32>,
    /// v1.1: the MIDI note the name starts with (`47_GreatFrame`).
    pub note: Option<u8>,
    /// v1.1: an order number after the group (`TOM_02_Mid`).
    pub order: Option<u32>,
    /// v1.1: the layer came from a word (SOFT 1, MEDIUM 2, HARD 3).
    pub layer_word: bool,
    /// v1.1: the group is not in the name or a group folder (a kit map's
    /// key, the note in the name, or the folder said it).
    pub guessed: bool,
}

impl DrumName {
    /// The piece this file belongs to: `GROUP[_Name][_Variant]`.
    pub fn piece_id(&self) -> String {
        let mut s = self.group.clone();
        for p in [&self.name, &self.variant] {
            if !p.is_empty() {
                if !s.is_empty() {
                    s.push('_');
                }
                s.push_str(p);
            }
        }
        s
    }

    /// The drum without its variant: `GROUP[_Name]` (the characters of a
    /// drum share it).
    pub fn base_id(&self) -> String {
        let mut s = self.group.clone();
        if !self.name.is_empty() {
            if !s.is_empty() {
                s.push('_');
            }
            s.push_str(&self.name);
        }
        s
    }
}

fn numbered(t: &str, prefix: &str) -> Option<u32> {
    let l = t.to_ascii_lowercase();
    let rest = l.strip_prefix(prefix)?;
    if rest.is_empty() || rest.len() > 3 || !rest.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    rest.parse().ok().filter(|&n| n >= 1)
}

fn is_upper_word(t: &str) -> bool {
    t.len() >= 2
        && t.chars().any(|c| c.is_ascii_alphabetic())
        && t.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

fn all_digits(t: &str) -> bool {
    !t.is_empty() && t.len() <= 3 && t.bytes().all(|c| c.is_ascii_digit())
}

/// A dynamics word as a layer: SOFT 1, MEDIUM 2, HARD 3.
fn layer_word(t: &str) -> Option<u32> {
    if !is_upper_word(t) {
        return None;
    }
    match t {
        "SOFT" | "PP" | "P" => Some(1),
        "MEDIUM" | "MED" | "MF" => Some(2),
        "HARD" | "LOUD" | "FF" => Some(3),
        _ => None,
    }
}

/// A note name (`C4` = 60, `F#2`, `Bb1`), for pack.toml keys.
pub fn note_number(t: &str) -> Option<u8> {
    let b = t.as_bytes();
    if b.is_empty() {
        return None;
    }
    let base: i32 = match b[0].to_ascii_uppercase() {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => return None,
    };
    let mut i = 1;
    let mut acc = 0;
    if i < b.len() && b[i] == b'#' {
        acc = 1;
        i += 1;
    } else if i + 1 < b.len() && b[i] == b'b' && (b[i + 1].is_ascii_digit() || b[i + 1] == b'-') {
        acc = -1;
        i += 1;
    }
    let oct = &t[i..];
    if oct.is_empty() || oct.len() > 2 || !oct.bytes().all(|c| c.is_ascii_digit() || c == b'-') {
        return None;
    }
    let o: i32 = oct.parse().ok()?;
    let n = (o + 1) * 12 + base + acc;
    (0..128).contains(&n).then_some(n as u8)
}

/// Read a stem: the layer and take from its end, a note from its start,
/// the group (its own, or `hint` when it has none), an order number, the
/// articulation, the name and the variant. The bool says whether the
/// group was the name's own.
pub fn parse_core(stem: &str, hint: Option<&str>) -> Option<(DrumName, bool)> {
    let mut toks: Vec<&str> = stem
        .split(['_', ' '])
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();
    let mut layer = None;
    let mut take = None;
    for _ in 0..2 {
        if let Some(t) = toks.last() {
            if take.is_none() {
                if let Some(n) = numbered(t, "rr") {
                    take = Some(n);
                    toks.pop();
                    continue;
                }
            }
            if layer.is_none() {
                if let Some(n) = numbered(t, "v") {
                    layer = Some(n);
                    toks.pop();
                    continue;
                }
            }
        }
    }
    let mut by_word = false;
    if layer.is_none() && toks.len() >= 2 {
        if let Some(l) = toks.last().and_then(|t| layer_word(t)) {
            layer = Some(l);
            by_word = true;
            toks.pop();
        }
    }
    if toks.is_empty() {
        return None;
    }
    // A MIDI note first ("47_GreatFrame", "58_CYM_02_CrashBright").
    let mut note = None;
    if toks.len() >= 2 && all_digits(toks[0]) {
        if let Ok(n) = toks[0].parse::<u32>() {
            if n < 128 {
                note = Some(n as u8);
                toks.remove(0);
            }
        }
    }
    // The group: the name's first word when it is one (a known group, the
    // hint's word, or an upper case word with more after it).
    let first = toks[0];
    let hint_is = hint.is_some_and(|f| norm(f) == norm(first));
    let more = toks.len() > 1;
    let own = hint_is
        || (more && (is_group_word(first) || is_upper_word(first)))
        || (!more && hint.is_none() && is_group_word(first));
    let group = if own {
        toks.remove(0).to_string()
    } else {
        hint.map(str::to_string).unwrap_or_default()
    };
    let group_up = group.to_ascii_uppercase();
    // An order number after the group ("TOM_02_Mid"), when more follows.
    let mut order = None;
    if toks.len() >= 2 && all_digits(toks[0]) {
        order = toks[0].parse().ok();
        toks.remove(0);
    }
    if toks.is_empty() {
        // "SUB_01": the number is the name.
        return Some((
            DrumName {
                group: group_up,
                name: order.map(|o: u32| format!("{o:02}")).unwrap_or_default(),
                layer,
                take,
                note,
                layer_word: by_word,
                ..Default::default()
            },
            own,
        ));
    }
    // The articulation: the last word or two (in the group's table).
    let mut art = None;
    let n = toks.len();
    if n >= 2 {
        let two = format!("{}{}", toks[n - 2], toks[n - 1]);
        if let Some(a) = art_kind(&group_up, &two) {
            art = Some(a.name.to_string());
            toks.truncate(n - 2);
        }
    }
    if art.is_none() {
        if let Some(t) = toks.last() {
            if let Some(a) = art_kind(&group_up, t) {
                art = Some(a.name.to_string());
                toks.pop();
            }
        }
    }
    // The name (its first word always; "SNARE_RAW_v1" is a snare called
    // RAW) and the variant: the upper case words after it.
    let mut name = Vec::new();
    let mut variant = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        if i > 0 && is_upper_word(t) {
            variant.push(*t);
        } else if variant.is_empty() {
            name.push(*t);
        } else {
            // A lower case word after a variant: part of the variant.
            variant.push(*t);
        }
    }
    Some((
        DrumName {
            group: group_up,
            name: name.join(""),
            variant: variant.join("_"),
            art,
            layer,
            take,
            note,
            order,
            layer_word: by_word,
            guessed: false,
        },
        own,
    ))
}

/// Read `<GROUP>_<Name>[_<Variant>][_<Art>]_v<N>_rr<N>` (the stem, without
/// its extension). `folder` is the group folder the file sits in (its
/// first folder below the pack), used when the name has no group of its
/// own. The layer and take may come in either order or be missing.
pub fn parse_name(stem: &str, folder: Option<&str>) -> Option<DrumName> {
    let (mut n, _) = parse_core(stem, folder)?;
    if n.group.is_empty() {
        n.group = "PERC".into();
    }
    Some(n)
}

// ---------------------------------------------------------------- pack.toml

/// A value in pack.toml.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Str(String),
    Num(f64),
    Bool(bool),
    List(Vec<Val>),
}

/// A pack.toml line without its comment (a `#` outside a string).
pub fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut esc = false;
    for (i, c) in line.char_indices() {
        match c {
            '\\' if in_str => esc = !esc,
            '"' if !esc => in_str = !in_str,
            '#' if !in_str => return &line[..i],
            _ => esc = false,
        }
        if c != '\\' {
            esc = false;
        }
    }
    line
}

/// A pack.toml value: a string, a number, a bool or a list of them.
pub fn parse_val(v: &str) -> Option<Val> {
    let v = v.trim();
    if let Some(inner) = v.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut in_str = false;
        for c in inner.chars() {
            match c {
                '"' => {
                    in_str = !in_str;
                    cur.push(c);
                }
                ',' if !in_str => {
                    if !cur.trim().is_empty() {
                        out.push(parse_val(&cur)?);
                    }
                    cur.clear();
                }
                _ => cur.push(c),
            }
        }
        if !cur.trim().is_empty() {
            out.push(parse_val(&cur)?);
        }
        return Some(Val::List(out));
    }
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        let mut out = String::new();
        let mut esc = false;
        for c in v[1..v.len() - 1].chars() {
            if esc {
                out.push(match c {
                    'n' => '\n',
                    't' => '\t',
                    other => other,
                });
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else {
                out.push(c);
            }
        }
        return Some(Val::Str(out));
    }
    match v {
        "true" => return Some(Val::Bool(true)),
        "false" => return Some(Val::Bool(false)),
        _ => {}
    }
    v.replace('_', "").parse::<f64>().ok().map(Val::Num)
}

/// A piece's settings in `pack.toml` (`[piece.ID]`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PieceToml {
    pub id: String,
    pub name: Option<String>,
    pub role: Option<String>,
    /// The top velocity of every layer but the last (1..126, rising).
    pub layers: Vec<u8>,
    pub crossfade: Option<u8>,
    /// `Art=42+46`.
    pub keys: Vec<(String, Vec<u8>)>,
    /// `Closed>Open,HalfOpen`.
    pub chokes: Vec<(String, Vec<String>)>,
    pub velocity: Option<f32>,
}

/// The drum part of `pack.toml` (`[drums]` and `[piece.ID]`), and the
/// pack's `name`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrumToml {
    /// The pack's `name` (top of the file).
    pub name: Option<String>,
    pub crossfade: Option<u8>,
    /// Velocity amount (%): how much velocity sets the level within a
    /// layer (NIRUSAMPLE's Velocity; SFZ amp_veltrack).
    pub velocity: Option<f32>,
    /// "random" (never the last take) or "cycle".
    pub round_robin: Option<String>,
    /// Layer tops for pieces with `layers.len() + 1` layers.
    pub layers: Vec<u8>,
    /// Kit maps to list (file names in the top folder); empty: all.
    pub kits: Vec<String>,
    pub choke_ms: Option<f32>,
    /// v1.1: folders that hold mic layers (`["RoomOnly", "Far"]`).
    pub mics: Vec<String>,
    /// v1.1: the character an AUTO KIT starts with.
    pub character: Option<String>,
    pub pieces: Vec<PieceToml>,
}

impl DrumToml {
    pub fn piece(&self, id: &str) -> Option<&PieceToml> {
        self.pieces.iter().find(|p| p.id.eq_ignore_ascii_case(id))
    }
}

fn parse_tops(v: &Val, warn: &mut Vec<String>, what: &str) -> Vec<u8> {
    let mut out = Vec::new();
    if let Val::List(l) = v {
        for x in l {
            if let Val::Num(n) = x {
                out.push(n.round().clamp(1.0, 126.0) as u8);
            }
        }
    }
    if out.windows(2).any(|w| w[1] <= w[0]) {
        warn.push(format!("pack.toml: {what} must rise"));
        out.clear();
    }
    out
}

fn strings(v: &Val) -> Vec<String> {
    match v {
        Val::List(l) => l
            .iter()
            .filter_map(|x| match x {
                Val::Str(s) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        Val::Str(s) => vec![s.clone()],
        _ => Vec::new(),
    }
}

/// `Closed=42+46` or `=36`.
pub fn parse_key_entry(s: &str) -> Option<(String, Vec<u8>)> {
    let (a, k) = s.split_once('=')?;
    let keys: Vec<u8> = k
        .split(['+', ' '])
        .filter(|x| !x.trim().is_empty())
        .filter_map(|x| {
            let x = x.trim();
            x.parse::<u8>()
                .ok()
                .or_else(|| note_number(x))
                .filter(|&n| n < 128)
        })
        .collect();
    (!keys.is_empty()).then(|| (a.trim().to_string(), keys))
}

/// Read the drum part of a pack.toml (`[drums]`, `[piece.ID]`) and its
/// name; the rest of the file is the instrument packs' (NIRUSAMPLE).
pub fn parse_drum_toml(text: &str, warn: &mut Vec<String>) -> DrumToml {
    let mut t = DrumToml::default();
    let mut table = String::new();
    let mut pending = String::new();
    for raw in text.lines() {
        let line = strip_comment(raw).trim();
        if !pending.is_empty() {
            pending.push(' ');
            pending.push_str(line);
            if !line.contains(']') {
                continue;
            }
        } else {
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && !line.contains('=') {
                table = line
                    .trim_matches(|c| c == '[' || c == ']')
                    .trim()
                    .to_string();
                if let Some(id) = table.strip_prefix("piece.") {
                    let id = id.trim().trim_matches('"').to_string();
                    if t.piece(&id).is_none() {
                        t.pieces.push(PieceToml {
                            id,
                            ..Default::default()
                        });
                    }
                }
                continue;
            }
            pending = line.to_string();
            if let Some((_, v)) = line.split_once('=') {
                if v.trim_start().starts_with('[') && !v.contains(']') {
                    continue;
                }
            }
        }
        let line = std::mem::take(&mut pending);
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim().trim_matches('"').to_string();
        if table.is_empty() {
            if k == "name" {
                if let Some(Val::Str(s)) = parse_val(v) {
                    t.name = Some(s);
                }
            }
            continue;
        }
        if table != "drums" && !table.starts_with("piece.") {
            continue;
        }
        let Some(val) = parse_val(v) else {
            warn.push(format!("pack.toml: cannot read the value of {k}"));
            continue;
        };
        let num = match &val {
            Val::Num(n) => Some(*n),
            _ => None,
        };
        if table == "drums" {
            match k.as_str() {
                "crossfade" => t.crossfade = num.map(|n| n.clamp(0.0, 40.0) as u8),
                "velocity" => t.velocity = num.map(|n| n.clamp(0.0, 100.0) as f32),
                "choke_ms" => t.choke_ms = num.map(|n| n.clamp(1.0, 500.0) as f32),
                "round_robin" => t.round_robin = strings(&val).first().map(|s| s.to_lowercase()),
                "layers" => t.layers = parse_tops(&val, warn, "layers"),
                "kits" => t.kits = strings(&val),
                "mics" => t.mics = strings(&val),
                "character" => t.character = strings(&val).first().cloned(),
                _ => warn.push(format!("pack.toml: drums.{k} is not used")),
            }
            continue;
        }
        let id = table["piece.".len()..].trim().trim_matches('"').to_string();
        let Some(p) = t.pieces.iter_mut().find(|p| p.id.eq_ignore_ascii_case(&id)) else {
            continue;
        };
        match k.as_str() {
            "name" => p.name = strings(&val).first().cloned(),
            "role" => p.role = strings(&val).first().map(|s| s.to_lowercase()),
            "layers" => p.layers = parse_tops(&val, warn, "layers"),
            "crossfade" => p.crossfade = num.map(|n| n.clamp(0.0, 40.0) as u8),
            "velocity" => p.velocity = num.map(|n| n.clamp(0.0, 100.0) as f32),
            "keys" => {
                for s in strings(&val) {
                    match parse_key_entry(&s) {
                        Some(e) => p.keys.push(e),
                        None => warn.push(format!("pack.toml: piece.{id} keys: \"{s}\"")),
                    }
                }
            }
            "chokes" => {
                for s in strings(&val) {
                    match s.split_once('>') {
                        Some((a, b)) => p.chokes.push((
                            a.trim().to_string(),
                            b.split(',')
                                .map(|x| x.trim().to_string())
                                .filter(|x| !x.is_empty())
                                .collect(),
                        )),
                        None => warn.push(format!("pack.toml: piece.{id} chokes: \"{s}\"")),
                    }
                }
            }
            _ => warn.push(format!("pack.toml: piece.{id}.{k} is not used")),
        }
    }
    t
}

// ---------------------------------------------------------------- the pack

/// A file of the pack.
#[derive(Clone, Debug, PartialEq)]
pub struct DrumFile {
    pub path: PathBuf,
    /// Relative to the pack ("SNARE/RAW/SNARE_FrozenLake_RAW_v3_rr2.wav").
    pub rel: String,
    pub n: DrumName,
    /// v1.1: the mic layer it is a hit of (index into `DrumPack::mics`);
    /// None: a close (main) hit of a piece.
    pub mic: Option<usize>,
}

/// v1.1: a mic layer of the pack: the same hits from another mic
/// position, in a folder of their own.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct MicLayer {
    /// For lists ("Room", "Crushed").
    pub name: String,
    /// Its folder in the pack ("RoomOnly").
    pub folder: String,
}

/// v1.1: a mic layer a piece has hits in.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PieceMic {
    /// Index into `DrumPack::mics`.
    pub mic: usize,
    /// How many of the piece's hits have one.
    pub files: usize,
    /// Its level (dB) and whether it plays, when no kit map says.
    pub db: f32,
    pub on: bool,
}

/// An articulation of a piece.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PieceArt {
    pub name: String,
    /// The keys it plays on (empty: every key; only a piece with one
    /// articulation).
    pub keys: Vec<u8>,
    /// The files (indices into `DrumPack::files`).
    pub files: Vec<usize>,
    /// Its layer numbers, softest first, and the takes in each.
    pub layers: Vec<(u32, usize)>,
    pub open: Option<f32>,
    pub hat: HatRole,
}

/// A drum of the pack.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Piece {
    pub id: String,
    /// For lists ("SNARE FrozenLake RAW", "HAT").
    pub label: String,
    pub group: String,
    /// kick, snare, hihat, ride, toms, cymbals or perc.
    pub role: String,
    pub arts: Vec<PieceArt>,
    pub cymbal: bool,
    /// Chokes: articulation names, (chokers, choked).
    pub chokes: Vec<(Vec<String>, Vec<String>)>,
    pub warnings: Vec<String>,
    /// v1.1: the drum without its variant (`SNARE_FrozenLake`) and the
    /// variant (its character, "RAW"; empty: none).
    pub base: String,
    pub variant: String,
    /// v1.1: the drum's own name ("FrozenLake").
    pub name: String,
    /// v1.1: the mic layers it has hits in.
    pub mics: Vec<PieceMic>,
    /// v1.1: the note its file names start with, and their order number.
    pub note: Option<u8>,
    pub order: Option<u32>,
    /// v1.1: the group was read from a kit map, a key or a folder, not
    /// from a name.
    pub guessed: bool,
}

impl Piece {
    pub fn layers(&self) -> usize {
        self.arts.iter().map(|a| a.layers.len()).max().unwrap_or(0)
    }
    pub fn takes(&self) -> usize {
        self.arts
            .iter()
            .flat_map(|a| a.layers.iter().map(|l| l.1))
            .max()
            .unwrap_or(0)
    }
    pub fn files(&self) -> usize {
        self.arts.iter().map(|a| a.files.len()).sum()
    }
    /// "Closed 42, Pedal 44, Open 46" (or "every key").
    pub fn key_text(&self) -> String {
        if self.arts.len() == 1 && self.arts[0].keys.is_empty() {
            return "every key".into();
        }
        self.arts
            .iter()
            .map(|a| {
                let k: Vec<String> = a.keys.iter().map(|k| k.to_string()).collect();
                format!("{} {}", a.name, k.join("+"))
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
    /// Whether it is a drum of the kit (a group of the table), not a
    /// plain sound (a drone, a bell, a field recording).
    pub fn is_drum(&self) -> bool {
        is_drum_group(&self.group)
    }
}

/// Where a kit map comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitKind {
    Csv,
    Sfz,
    /// v1.1: built from the names (no kit map in the pack).
    Auto,
}

/// One key of a kit map.
#[derive(Clone, Debug, PartialEq)]
pub struct KitRow {
    pub key: u8,
    /// The piece (index into `DrumPack::pieces`) and its articulation.
    pub piece: usize,
    pub art: usize,
    /// What the map itself says (CSV: Layers and RR).
    pub layers: Option<usize>,
    pub takes: Option<usize>,
    /// v1.1: the mic layers that play with it: (index into
    /// `DrumPack::mics`, level in dB).
    pub mics: Vec<(usize, f32)>,
    /// v1.1: an extra pad (an AUTO KIT's sound after the drums).
    pub pad: bool,
}

/// A kit map in the top folder.
#[derive(Clone, Debug, PartialEq)]
pub struct KitMap {
    pub name: String,
    pub path: PathBuf,
    pub kind: KitKind,
    pub rows: Vec<KitRow>,
    pub warnings: Vec<String>,
}

impl KitMap {
    /// The row of `key`.
    pub fn row(&self, key: u8) -> Option<&KitRow> {
        self.rows.iter().find(|r| r.key == key)
    }
}

/// A layered drum pack as read from its folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrumPack {
    pub dir: PathBuf,
    pub name: String,
    pub files: Vec<DrumFile>,
    pub pieces: Vec<Piece>,
    pub kits: Vec<KitMap>,
    pub toml: DrumToml,
    /// Velocity ranges a kit SFZ gives files (by file index).
    pub sfz_ranges: Vec<Option<(u8, u8)>>,
    /// The SFZ's amp_veltrack (percent), when a kit SFZ has one.
    pub sfz_veltrack: Option<f32>,
    /// Audio files whose names could not be read.
    pub unknown: Vec<String>,
    pub warnings: Vec<String>,
    /// v1.1: the mic layers (folders of other mic positions).
    pub mics: Vec<MicLayer>,
}

/// Whether a path is a WAV or FLAC file (by its extension).
pub fn is_audio(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

fn hidden(p: &Path) -> bool {
    p.file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with('.'))
}

/// How deep pieces may sit: GROUP/TREATMENT/file, an add-on folder
/// with a folder per piece (RIDES/DarkWash20/file), and a level more.
const MAX_DEPTH: usize = 4;

/// Folders in the top folder that hold no drums.
fn skipped(n: &str) -> bool {
    matches!(norm(n).as_str(), "demo" | "demos" | "docs" | "doc" | "midi")
}

/// Folders that only say the files are audio (never a variant).
fn format_folder(n: &str) -> bool {
    matches!(
        norm(n).as_str(),
        "wav" | "wavs" | "flac" | "audio" | "samples" | "sample" | "oneshots" | "hits" | "sounds"
    )
}

/// Audio files in the pack's folders at any depth up to `MAX_DEPTH`
/// (group folders, treatment folders, add-on folders with a folder per
/// piece), with the folders each is in, top first. Folders named
/// Demo(s), Docs or MIDI in the top folder are not drums.
fn walk(dir: &Path, depth: usize, chain: &[String], out: &mut Vec<(PathBuf, Vec<String>)>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut es: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| !hidden(p))
        .collect();
    es.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
    for p in es {
        if p.is_dir() {
            let n = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if depth == 0 && skipped(&n) {
                continue;
            }
            if depth < MAX_DEPTH {
                let mut c = chain.to_vec();
                c.push(n);
                walk(&p, depth + 1, &c, out);
            }
        } else if is_audio(&p) && depth > 0 {
            out.push((p, chain.to_vec()));
        }
    }
}

/// A file name without its extension.
pub fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Whether `dir` is a layered drum pack: audio in group folders, most of
/// it with `_v<N>` or `_rr<N>` in the name, or a pack.toml with
/// `[drums]`. One-sample NIRU-DS packs are drum packs too (`is_kit_pack`),
/// just not layered ones.
pub fn is_drum_pack(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    if std::fs::read_to_string(dir.join("pack.toml"))
        .is_ok_and(|t| t.lines().any(|l| l.trim() == "[drums]"))
    {
        return true;
    }
    let mut files = Vec::new();
    walk(dir, 0, &[], &mut files);
    if files.len() < 2 {
        return false;
    }
    let marked = files
        .iter()
        .filter(|(p, _)| {
            let s = stem(p);
            let last = s.rsplit('_').next().unwrap_or("");
            numbered(last, "v").is_some() || numbered(last, "rr").is_some()
        })
        .count();
    marked >= 2 && marked * 2 >= files.len()
}

/// v1.1: whether `dir` is a drum pack of any kind NIRUDRUMS and KIT TO
/// TRACKS play: layered, a kit map in the top folder, or one-sample hits
/// whose names (or folders) say their drum or their key.
pub fn is_kit_pack(dir: &Path) -> bool {
    if is_drum_pack(dir) {
        return true;
    }
    if !dir.is_dir() {
        return false;
    }
    let mut files = Vec::new();
    walk(dir, 0, &[], &mut files);
    if files.len() < 2 {
        return false;
    }
    let named = files
        .iter()
        .filter(|(p, chain)| {
            parse_core(&stem(p), None).is_some_and(|(n, own)| {
                n.note.is_some()
                    || (own && is_drum_group(&n.group))
                    || chain.iter().any(|f| is_drum_group(f))
            })
        })
        .count();
    named >= 2 && named * 2 >= files.len()
}

fn label_of(n: &DrumName) -> String {
    let mut s = n.group.clone();
    for p in [&n.name, &n.variant] {
        if !p.is_empty() {
            if !s.is_empty() {
                s.push(' ');
            }
            s.push_str(&p.replace('_', " "));
        }
    }
    s
}

/// A mic folder's name for lists: "RoomOnly" is Room.
fn mic_label(folder: &str) -> String {
    let n = folder.trim();
    let lower = n.to_ascii_lowercase();
    let cut = if lower.ends_with("only") && n.len() > 4 {
        &n[..n.len() - 4]
    } else {
        n
    };
    let cut = cut.trim_end_matches(['_', '-', ' ']);
    if cut.is_empty() {
        n.to_string()
    } else {
        cut.to_string()
    }
}

/// CSV columns that name a mic layer folder.
const MIC_COLS: &[&str] = &["additional", "mic", "mics", "miclayer", "extra"];

/// The mic layer folders a CSV map names (its `Additional` column).
fn csv_mic_folders(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let Some(head) = lines.next() else {
        return Vec::new();
    };
    let head: Vec<String> = head
        .split([',', ';'])
        .map(|x| norm(x.trim().trim_matches('"')))
        .collect();
    let Some(ca) = head.iter().position(|h| MIC_COLS.contains(&h.as_str())) else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for l in lines {
        if let Some(v) = l.split([',', ';']).nth(ca) {
            for f in v.split(['+', '|', ' ']) {
                let f = f.trim().trim_matches('"');
                if !f.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(f)) {
                    out.push(f.to_string());
                }
            }
        }
    }
    out
}

/// A file found by `walk`, while groups are decided.
struct Found {
    path: PathBuf,
    rel: String,
    chain: Vec<String>,
    mic: Option<usize>,
    /// The group from the name or a group folder (canonical for folders).
    group: Option<String>,
    own: bool,
    /// The folder a missing variant comes from.
    var_folder: Option<String>,
    note: Option<u8>,
    votes: Vec<String>,
}

/// Read a pack folder (names only; no audio is opened).
pub fn read(dir: &Path) -> Result<DrumPack, String> {
    if !dir.is_dir() {
        return Err(format!("{}: not a folder", dir.display()));
    }
    let mut d = DrumPack {
        dir: dir.to_path_buf(),
        ..Default::default()
    };
    let folder = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Drums".into());
    if let Ok(text) = std::fs::read_to_string(dir.join("pack.toml")) {
        d.toml = parse_drum_toml(&text, &mut d.warnings);
    }
    d.name = d.toml.name.clone().unwrap_or_else(|| {
        folder
            .strip_prefix("NIRU-DS-")
            .filter(|s| !s.is_empty())
            .unwrap_or(&folder)
            .to_string()
    });
    // Kit maps: CSV and SFZ files in the top folder and in its folders
    // (an add-on's own map next to its pieces).
    let mut tops: Vec<PathBuf> = Vec::new();
    map_files(dir, 0, &mut tops);
    tops.sort_by(|a, b| {
        let da = a
            .strip_prefix(dir)
            .map(|r| r.components().count())
            .unwrap_or(9);
        let db = b
            .strip_prefix(dir)
            .map(|r| r.components().count())
            .unwrap_or(9);
        da.cmp(&db)
            .then_with(|| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()))
    });
    if !d.toml.kits.is_empty() {
        tops.retain(|p| {
            let n = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let rel = p
                .strip_prefix(dir)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            d.toml
                .kits
                .iter()
                .any(|k| k.eq_ignore_ascii_case(&n) || k.eq_ignore_ascii_case(&rel))
        });
    }
    let is_sfz = |p: &Path| {
        p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("sfz"))
    };
    // Mic layer folders: pack.toml's, a CSV's Additional column, and
    // folders called "...Only".
    let mut mic_folders: Vec<String> = d.toml.mics.clone();
    for p in tops.iter().filter(|p| !is_sfz(p)) {
        for f in csv_mic_folders(p) {
            if !mic_folders.iter().any(|x| x.eq_ignore_ascii_case(&f)) {
                mic_folders.push(f);
            }
        }
    }
    let mut found_raw = Vec::new();
    walk(dir, 0, &[], &mut found_raw);
    for (_, chain) in &found_raw {
        for f in chain {
            let l = f.to_ascii_lowercase();
            if l.ends_with("only")
                && l.len() > 4
                && !mic_folders.iter().any(|x| x.eq_ignore_ascii_case(f))
            {
                mic_folders.push(f.clone());
            }
        }
    }
    // Only folders that exist are mic layers.
    mic_folders.retain(|m| {
        found_raw
            .iter()
            .any(|(_, c)| c.iter().any(|f| f.eq_ignore_ascii_case(m)))
    });
    for m in &mic_folders {
        d.mics.push(MicLayer {
            name: mic_label(m),
            folder: m.clone(),
        });
    }
    let mic_of = |f: &str| d.mics.iter().position(|m| m.folder.eq_ignore_ascii_case(f));
    // First reading: what the names and folders say.
    let mut found: Vec<Found> = Vec::new();
    for (p, chain) in found_raw {
        let rel = p
            .strip_prefix(dir)
            .unwrap_or(&p)
            .to_string_lossy()
            .into_owned();
        let mic = chain.iter().find_map(|f| mic_of(f));
        let folders: Vec<&String> = chain.iter().filter(|f| mic_of(f).is_none()).collect();
        let Some((n, own)) = parse_core(&stem(&p), None) else {
            d.unknown.push(rel);
            continue;
        };
        let group = if own {
            Some(n.group.clone())
        } else {
            folders.iter().rev().find_map(|f| {
                if norm(f) == "fx" {
                    Some("FX".to_string())
                } else if is_drum_group(f) {
                    // An upper case folder as written (v1: "PERC/"), others
                    // by the table's name ("Kicks/" is KICK).
                    Some(if is_upper_word(f) {
                        f.to_string()
                    } else {
                        group_kind(f).name.to_string()
                    })
                } else {
                    None
                }
            })
        };
        let var_folder = folders
            .iter()
            .rev()
            .find(|f| is_upper_word(f) && !is_group_word(f) && !format_folder(f))
            .map(|f| f.to_string());
        found.push(Found {
            path: p,
            rel,
            chain,
            mic,
            group,
            own,
            var_folder,
            note: n.note,
            votes: Vec::new(),
        });
    }
    // Groups the kit maps say: the key a map plays a file on (a General
    // MIDI kit key) for files whose names and folders have none.
    if found.iter().any(|f| f.group.is_none()) {
        let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let index: Vec<PathBuf> = found.iter().map(|f| canon(&f.path)).collect();
        for p in &tops {
            if is_sfz(p) {
                let s = crate::sfz::parse(p);
                let off = s.note_offset();
                for r in &s.regions {
                    let Some(sample) = r.get("sample") else {
                        continue;
                    };
                    let Some(key) = r.key("key").or_else(|| r.key("lokey")).map(|k| k + off) else {
                        continue;
                    };
                    if !(0..128).contains(&key) || !is_gm_kit_key(key as u8) {
                        continue;
                    }
                    let sp = canon(&s.sample_path(sample));
                    if let Some(fi) = index.iter().position(|x| *x == sp) {
                        if found[fi].group.is_none() {
                            found[fi].votes.push(gm_group(key as u8).name.to_string());
                        }
                    }
                }
            } else {
                for (key, sample, channel) in csv_rows(p) {
                    if !is_gm_kit_key(key) {
                        continue;
                    }
                    let want = parse_core(&sample, None).map(|x| norm(&x.0.name));
                    for f in found.iter_mut().filter(|f| f.group.is_none()) {
                        let n = parse_core(&stem(&f.path), None).map(|x| norm(&x.0.name));
                        let in_folder = channel.is_empty()
                            || f.chain.iter().any(|c| c.eq_ignore_ascii_case(&channel));
                        if n.is_some() && n == want && in_folder && f.mic.is_none() {
                            f.votes.push(gm_group(key).name.to_string());
                        }
                    }
                }
            }
        }
        // A folder's files share the group most of its voted files have.
        let mut folder_votes: Vec<(String, Vec<String>)> = Vec::new();
        for f in &found {
            if f.votes.is_empty() || f.mic.is_some() {
                continue;
            }
            let key = f.chain.join("/");
            match folder_votes.iter_mut().find(|x| x.0 == key) {
                Some(x) => x.1.extend(f.votes.iter().cloned()),
                None => folder_votes.push((key, f.votes.clone())),
            }
        }
        let most = |v: &[String]| -> Option<String> {
            let mut best: Option<(&String, usize)> = None;
            for g in v {
                let n = v.iter().filter(|x| *x == g).count();
                if best.is_none_or(|b| n > b.1) {
                    best = Some((g, n));
                }
            }
            best.map(|b| b.0.clone())
        };
        for f in found.iter_mut().filter(|f| f.group.is_none()) {
            let key = f.chain.join("/");
            let from_folder = folder_votes
                .iter()
                .find(|x| x.0 == key)
                .and_then(|x| most(&x.1));
            if let Some(g) = most(&f.votes).or(from_folder) {
                f.group = Some(g);
            }
        }
    }
    // The final names.
    for f in found {
        let s = stem(&f.path);
        let mut var_folder = f.var_folder.clone();
        let guessed = match &f.group {
            Some(_) => !f.own && !f.chain.iter().any(|c| is_group_word(c)),
            None => true,
        };
        let hint = match &f.group {
            Some(g) => g.clone(),
            None => {
                if let Some(k) = f.note {
                    gm_group(k).name.to_string()
                } else if let Some(v) = var_folder.take() {
                    // A folder that is no group and no variant word: the
                    // group, as v1 read it.
                    v.to_ascii_uppercase()
                } else {
                    f.chain
                        .iter()
                        .find(|c| !format_folder(c) && mic_of(c).is_none())
                        .map(|c| c.to_ascii_uppercase())
                        .unwrap_or_else(|| "PERC".into())
                }
            }
        };
        let Some((mut n, _)) = parse_core(&s, Some(&hint)) else {
            d.unknown.push(f.rel);
            continue;
        };
        if n.group.is_empty() {
            n.group = hint;
        }
        n.guessed = guessed;
        if n.variant.is_empty() {
            if let Some(v) = var_folder {
                if !v.eq_ignore_ascii_case(&n.group) {
                    n.variant = v;
                }
            }
        }
        d.files.push(DrumFile {
            path: f.path,
            rel: f.rel,
            n,
            mic: f.mic,
        });
    }
    if d.files.iter().all(|f| f.mic.is_some()) {
        return Err("no drum hits found (GROUP/GROUP_Name_v1_rr1.wav)".into());
    }
    // Pieces, in the order of the table's groups, then the others.
    let mut ids: Vec<(String, Option<u32>)> = Vec::new();
    for f in d.files.iter().filter(|f| f.mic.is_none()) {
        let id = f.n.piece_id();
        match ids.iter_mut().find(|i| i.0.eq_ignore_ascii_case(&id)) {
            Some(i) => {
                if let Some(o) = f.n.order {
                    i.1 = Some(i.1.map_or(o, |x| x.min(o)));
                }
            }
            None => ids.push((id, f.n.order)),
        }
    }
    let rank = |id: &str| {
        let g = id.split('_').next().unwrap_or("");
        let gk = group_kind(g);
        GROUPS
            .iter()
            .position(|x| std::ptr::eq(x, gk))
            .unwrap_or(GROUPS.len())
    };
    ids.sort_by(|a, b| {
        rank(&a.0)
            .cmp(&rank(&b.0))
            .then_with(|| {
                let ga = a.0.split('_').next().unwrap_or("");
                let gb = b.0.split('_').next().unwrap_or("");
                if rank(&a.0) == GROUPS.len() {
                    natural_cmp(ga, gb)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| a.1.unwrap_or(0).cmp(&b.1.unwrap_or(0)))
            .then_with(|| natural_cmp(&a.0, &b.0))
    });
    for (id, _) in ids {
        let piece = build_piece(&d, &id);
        d.pieces.push(piece);
    }
    // The mic layers each piece has hits in.
    for pi in 0..d.pieces.len() {
        let mut mics = Vec::new();
        for m in 0..d.mics.len() {
            let n = d.pieces[pi]
                .arts
                .iter()
                .flat_map(|a| a.files.iter())
                .filter(|&&f| mic_file(&d, f, m).is_some())
                .count();
            if n > 0 {
                mics.push(PieceMic {
                    mic: m,
                    files: n,
                    db: MIC_DB,
                    on: false,
                });
            }
        }
        d.pieces[pi].mics = mics;
    }
    d.sfz_ranges = vec![None; d.files.len()];
    for p in &tops {
        let k = if is_sfz(p) {
            read_sfz_map(&mut d, p)
        } else {
            read_csv_map(&d, p)
        };
        if let Some(k) = k {
            d.kits.push(k);
        }
    }
    // A CSV's mic layers at the level its SFZ twin (same name) gives.
    for i in 0..d.kits.len() {
        if d.kits[i].kind != KitKind::Csv {
            continue;
        }
        let Some(j) = (0..d.kits.len())
            .find(|&j| d.kits[j].kind == KitKind::Sfz && d.kits[j].name == d.kits[i].name)
        else {
            continue;
        };
        let twin = d.kits[j].clone();
        for r in d.kits[i].rows.iter_mut() {
            if let Some(t) = twin.row(r.key) {
                for m in r.mics.iter_mut() {
                    if let Some(x) = t.mics.iter().find(|x| x.0 == m.0) {
                        m.1 = x.1;
                    }
                }
            }
        }
    }
    // Pieces' own mic levels: the first kit map that plays the mic with
    // the piece; a pack without kit maps plays every mic layer.
    let no_maps = d.kits.is_empty();
    for pi in 0..d.pieces.len() {
        for k in 0..d.pieces[pi].mics.len() {
            let m = d.pieces[pi].mics[k].mic;
            let from_map = d
                .kits
                .iter()
                .flat_map(|kit| kit.rows.iter())
                .filter(|r| r.piece == pi)
                .find_map(|r| r.mics.iter().find(|x| x.0 == m).map(|x| x.1));
            let pm = &mut d.pieces[pi].mics[k];
            match from_map {
                Some(db) => {
                    pm.db = db;
                    pm.on = true;
                }
                None => pm.on = no_maps,
            }
        }
    }
    if d.kits.is_empty() {
        if let Some(k) = auto_kit(&d) {
            d.kits.push(k);
        }
    }
    Ok(d)
}

/// The mic layer `mic`'s hit of close file `f` (same name, articulation,
/// layer and take).
pub fn mic_file(d: &DrumPack, f: usize, mic: usize) -> Option<usize> {
    let c = &d.files[f].n;
    let want = norm(&format!("{}{}", c.name, c.art.clone().unwrap_or_default()));
    let plain = norm(&c.name);
    d.files.iter().position(|x| {
        x.mic == Some(mic)
            && x.n.layer.unwrap_or(1) == c.layer.unwrap_or(1)
            && x.n.take.unwrap_or(1) == c.take.unwrap_or(1)
            // Its own group when both name one (`RoomOnly/KICK/KICK_X`
            // is not the room of a `GONG_X`).
            && (x.n.guessed
                || c.guessed
                || !is_group_word(&x.n.group)
                || !is_group_word(&c.group)
                || std::ptr::eq(group_kind(&x.n.group), group_kind(&c.group)))
            && {
                let have = norm(&format!("{}{}", x.n.name, x.n.art.clone().unwrap_or_default()));
                have == want || (c.art.is_none() && norm(&x.n.name) == plain && x.n.art.is_none())
            }
    })
}

/// (key, sample, channel) rows of a CSV map, for the first reading.
fn csv_rows(path: &Path) -> Vec<(u8, String, String)> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let Some(head) = lines.next() else {
        return Vec::new();
    };
    let head: Vec<String> = head
        .split([',', ';'])
        .map(|x| norm(x.trim().trim_matches('"')))
        .collect();
    let col = |ns: &[&str]| head.iter().position(|h| ns.contains(&h.as_str()));
    let Some(cm) = col(KEY_COLS) else {
        return Vec::new();
    };
    let Some(ci) = col(NAME_COLS) else {
        return Vec::new();
    };
    let cv = col(VERSION_COLS);
    lines
        .filter_map(|l| {
            let f: Vec<&str> = l
                .split([',', ';'])
                .map(|x| x.trim().trim_matches('"'))
                .collect();
            let key = f.get(cm)?.parse::<u8>().ok().filter(|k| *k < 128)?;
            Some((
                key,
                f.get(ci)?.to_string(),
                cv.and_then(|c| f.get(c)).unwrap_or(&"").to_string(),
            ))
        })
        .collect()
}

/// CSV and SFZ files under `dir` (not in Demo, Docs or MIDI folders).
fn map_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for p in rd.flatten().map(|e| e.path()).filter(|p| !hidden(p)) {
        if p.is_dir() {
            let n = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if depth < MAX_DEPTH - 1 && !(depth == 0 && skipped(&n)) {
                map_files(&p, depth + 1, out);
            }
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("csv") || e.eq_ignore_ascii_case("sfz"))
        {
            out.push(p);
        }
    }
}

/// A kit map's name: its path in the pack without the extension
/// ("FROST", "RIDES/MIDI").
fn map_name(d: &DrumPack, path: &Path) -> String {
    let rel = path.strip_prefix(&d.dir).unwrap_or(path);
    let mut n = rel.with_extension("").to_string_lossy().replace('\\', "/");
    if n.is_empty() {
        n = stem(path);
    }
    n
}

/// The layer ranges of articulation `a` of piece `p`: (lovel, hivel) per
/// layer, softest first.
pub fn layer_ranges(d: &DrumPack, p: &Piece, a: &PieceArt) -> Vec<(u8, u8)> {
    let nl = a.layers.len().max(1);
    let tops: Vec<u8> = d
        .toml
        .piece(&p.id)
        .map(|t| t.layers.clone())
        .filter(|t| t.len() + 1 == nl)
        .or_else(|| Some(d.toml.layers.clone()).filter(|t| t.len() + 1 == nl))
        .unwrap_or_default();
    if !tops.is_empty() {
        let mut out = Vec::new();
        let mut lo = 1u8;
        for k in 0..nl {
            let hi = tops.get(k).copied().unwrap_or(127);
            out.push((lo, hi.max(lo)));
            lo = hi.saturating_add(1).min(127);
        }
        return out;
    }
    // From a kit SFZ: every file of the layer agrees on one range.
    let from_sfz: Vec<Option<(u8, u8)>> = a
        .layers
        .iter()
        .map(|(l, _)| {
            a.files
                .iter()
                .filter(|&&f| d.files[f].n.layer.unwrap_or(1) == *l)
                .find_map(|&f| d.sfz_ranges.get(f).copied().flatten())
        })
        .collect();
    if from_sfz.iter().all(|r| r.is_some()) && !from_sfz.is_empty() {
        return from_sfz.into_iter().flatten().collect();
    }
    (0..nl)
        .map(|li| ((li * 127 / nl) as u8 + 1, ((li + 1) * 127 / nl) as u8))
        .collect()
}

fn build_piece(d: &DrumPack, id: &str) -> Piece {
    let files: Vec<usize> = (0..d.files.len())
        .filter(|&i| d.files[i].mic.is_none() && d.files[i].n.piece_id().eq_ignore_ascii_case(id))
        .collect();
    let n0 = d.files[files[0]].n.clone();
    let gk = group_kind(&n0.group);
    let toml = d.toml.piece(id);
    // A sound whose key is in its name is named by its own name.
    let label = if n0.guessed && n0.note.is_some() {
        let mut s = n0.name.clone();
        if !n0.variant.is_empty() {
            s.push(' ');
            s.push_str(&n0.variant.replace('_', " "));
        }
        s
    } else {
        label_of(&n0)
    };
    let mut p = Piece {
        id: id.to_string(),
        label: toml.and_then(|t| t.name.clone()).unwrap_or(label),
        group: n0.group.clone(),
        role: toml.and_then(|t| t.role.clone()).unwrap_or_else(|| {
            // A ride among the cymbals (`CYM_02_Ride`) plays as one.
            if gk.role == "cymbals" && norm(&n0.name).starts_with("ride") {
                "ride".to_string()
            } else {
                gk.role.to_string()
            }
        }),
        cymbal: gk.cymbal,
        base: n0.base_id(),
        variant: n0.variant.clone(),
        name: n0.name.clone(),
        note: files.iter().find_map(|&f| d.files[f].n.note),
        order: files.iter().filter_map(|&f| d.files[f].n.order).min(),
        guessed: n0.guessed,
        ..Default::default()
    };
    let by_word = files.iter().any(|&f| d.files[f].n.layer_word);
    // Articulations in the table's order, unknown ones after.
    let mut names: Vec<String> = Vec::new();
    for &f in &files {
        let a = d.files[f].n.art.clone().unwrap_or_default();
        if !names.contains(&a) {
            names.push(a);
        }
    }
    let pos = |a: &str| {
        gk.arts
            .iter()
            .position(|k| k.name == a)
            .unwrap_or(gk.arts.len())
    };
    names.sort_by_key(|a| pos(a));
    let mut free = 60u8;
    let mut used: Vec<u8> = Vec::new();
    let single = names.len() == 1;
    for a in &names {
        let mine: Vec<usize> = files
            .iter()
            .copied()
            .filter(|&f| d.files[f].n.art.clone().unwrap_or_default() == *a)
            .collect();
        let kind = gk.arts.iter().find(|k| k.name == a.as_str());
        let mut layers: Vec<u32> = mine
            .iter()
            .map(|&f| d.files[f].n.layer.unwrap_or(1))
            .collect();
        layers.sort_unstable();
        layers.dedup();
        let lt: Vec<(u32, usize)> = layers
            .iter()
            .map(|&l| {
                (
                    l,
                    mine.iter()
                        .filter(|&&f| d.files[f].n.layer.unwrap_or(1) == l)
                        .count(),
                )
            })
            .collect();
        let shown = if a.is_empty() { "Hit" } else { a.as_str() };
        // Gaps and uneven takes (SOFT and HARD with no MEDIUM is no gap).
        if let (Some(&lo), Some(&hi), false) = (layers.first(), layers.last(), by_word) {
            let missing: Vec<String> = (lo.min(1)..=hi)
                .filter(|l| *l >= 1 && !layers.contains(l))
                .map(|l| format!("v{l}"))
                .collect();
            if !missing.is_empty() {
                p.warnings.push(format!(
                    "{} {shown}: layer {} missing",
                    p.label,
                    missing.join(", ")
                ));
            }
        }
        let mut takes: Vec<usize> = lt.iter().map(|x| x.1).collect();
        takes.dedup();
        if takes.len() > 1 {
            p.warnings.push(format!(
                "{} {shown}: layers have {} takes",
                p.label,
                lt.iter()
                    .map(|x| x.1.to_string())
                    .collect::<Vec<_>>()
                    .join("/")
            ));
        }
        for &l in &layers {
            let mut rr: Vec<u32> = mine
                .iter()
                .filter(|&&f| d.files[f].n.layer.unwrap_or(1) == l)
                .map(|&f| d.files[f].n.take.unwrap_or(1))
                .collect();
            rr.sort_unstable();
            let n = rr.len();
            rr.dedup();
            if rr.len() < n {
                p.warnings
                    .push(format!("{} {shown} v{l}: a take is there twice", p.label));
            }
        }
        // Keys: pack.toml, else the table, else free keys from 60. A
        // piece with one articulation plays on every key.
        let keys: Vec<u8> = if let Some(k) = toml.and_then(|t| {
            t.keys
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(a) || (a.is_empty() && n.is_empty()))
        }) {
            k.1.clone()
        } else if single {
            Vec::new()
        } else if let Some(k) = kind.filter(|k| !used.contains(&k.key)) {
            vec![k.key]
        } else {
            while used.contains(&free) && free < 127 {
                free += 1;
            }
            vec![free]
        };
        used.extend(&keys);
        p.arts.push(PieceArt {
            name: shown.to_string(),
            keys,
            files: mine,
            layers: lt,
            open: kind.and_then(|k| k.open),
            hat: kind.map(|k| k.hat).unwrap_or_default(),
        });
    }
    // Chokes: pack.toml, else what closes chokes what rings.
    if let Some(t) = toml.filter(|t| !t.chokes.is_empty()) {
        for (a, b) in &t.chokes {
            p.chokes.push((vec![a.clone()], b.clone()));
        }
    } else {
        let closes: Vec<String> = p
            .arts
            .iter()
            .filter(|a| a.hat == HatRole::Closes)
            .map(|a| a.name.clone())
            .collect();
        let rings: Vec<String> = p
            .arts
            .iter()
            .filter(|a| a.hat == HatRole::Rings)
            .map(|a| a.name.clone())
            .collect();
        if !closes.is_empty() && !rings.is_empty() {
            p.chokes.push((closes, rings));
        }
    }
    p
}

/// Which piece and articulation a file is.
fn file_place(d: &DrumPack, f: usize) -> Option<(usize, usize)> {
    d.pieces.iter().enumerate().find_map(|(pi, p)| {
        p.arts
            .iter()
            .position(|a| a.files.contains(&f))
            .map(|ai| (pi, ai))
    })
}

fn read_sfz_map(d: &mut DrumPack, path: &Path) -> Option<KitMap> {
    let s = crate::sfz::parse(path);
    let off = s.note_offset();
    let mut k = KitMap {
        name: map_name(d, path),
        path: path.to_path_buf(),
        kind: KitKind::Sfz,
        rows: Vec::new(),
        warnings: Vec::new(),
    };
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let index: Vec<PathBuf> = d.files.iter().map(|f| canon(&f.path)).collect();
    let mut missing = 0;
    // Mic layer regions stacked on a key: (key, mic, level).
    let mut stacked: Vec<(u8, usize, f32)> = Vec::new();
    // The close hit's own volume per key: the mic levels are kept
    // against it (a kit with close -12 and room -20 has the room 8 dB
    // under the close hit).
    let mut close_db: Vec<(u8, f32)> = Vec::new();
    for r in &s.regions {
        let Some(sample) = r.get("sample") else {
            continue;
        };
        if d.sfz_veltrack.is_none() {
            d.sfz_veltrack = r.num("amp_veltrack");
        }
        let p = canon(&s.sample_path(sample));
        let Some(fi) = index.iter().position(|x| *x == p) else {
            missing += 1;
            continue;
        };
        let lo = r.num("lovel").unwrap_or(1.0).clamp(1.0, 127.0) as u8;
        let hi = r.num("hivel").unwrap_or(127.0).clamp(1.0, 127.0) as u8;
        if d.sfz_ranges[fi].is_none() {
            d.sfz_ranges[fi] = Some((lo, hi.max(lo)));
        }
        let key = r.key("key").or_else(|| r.key("lokey")).unwrap_or(-1) + off;
        if !(0..128).contains(&key) {
            continue;
        }
        if let Some(m) = d.files[fi].mic {
            let db = r.num("volume").unwrap_or(0.0).clamp(-144.0, 12.0);
            if !stacked.iter().any(|x| x.0 == key as u8 && x.1 == m) {
                stacked.push((key as u8, m, db));
            }
            continue;
        }
        if k.rows.iter().any(|x| x.key == key as u8) {
            continue;
        }
        close_db.push((
            key as u8,
            r.num("volume").unwrap_or(0.0).clamp(-144.0, 12.0),
        ));
        if let Some((pi, ai)) = file_place(d, fi) {
            k.rows.push(KitRow {
                key: key as u8,
                piece: pi,
                art: ai,
                layers: None,
                takes: None,
                mics: Vec::new(),
                pad: false,
            });
        }
    }
    for (key, m, db) in stacked {
        let c = close_db
            .iter()
            .find(|x| x.0 == key)
            .map(|x| x.1)
            .unwrap_or(0.0);
        if let Some(row) = k.rows.iter_mut().find(|r| r.key == key) {
            row.mics.push((m, (db - c).clamp(-60.0, 12.0)));
        }
    }
    if missing > 0 {
        k.warnings.push(format!(
            "{}: {missing} regions name files not in the pack",
            k.name
        ));
    }
    k.rows.sort_by_key(|r| r.key);
    (!k.rows.is_empty()).then_some(k)
}

const KEY_COLS: &[&str] = &["midi", "key", "note", "midinote", "midikey", "notenumber"];
const NAME_COLS: &[&str] = &[
    "instrument",
    "name",
    "piece",
    "sound",
    "drum",
    "articulation",
    "sample",
];
const VERSION_COLS: &[&str] = &[
    "version",
    "variant",
    "treatment",
    "type",
    "channel",
    "folder",
];

fn read_csv_map(d: &DrumPack, path: &Path) -> Option<KitMap> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let head: Vec<String> = lines
        .next()?
        .split([',', ';'])
        .map(|x| norm(x.trim().trim_matches('"')))
        .collect();
    let col = |ns: &[&str]| head.iter().position(|h| ns.contains(&h.as_str()));
    // A key column and a name column, whatever the header calls them:
    // MIDI,Instrument,Version,Layers,RR and MIDI,Ride are both maps.
    let cm = col(KEY_COLS)?;
    let cv = col(VERSION_COLS);
    let cl = col(&["layers", "velocitylayers", "vel"]);
    let cr = col(&["rr", "roundrobin", "roundrobins", "takes"]);
    let ca = col(MIC_COLS);
    let ci = col(NAME_COLS).or_else(|| {
        (0..head.len())
            .find(|&i| i != cm && Some(i) != cv && Some(i) != cl && Some(i) != cr && Some(i) != ca)
    })?;
    // A name column called after a group (Ride, Kick): its pieces first.
    let head_group = {
        let g = group_kind(&head[ci]);
        (!g.name.is_empty()).then_some(g.name)
    };
    let mut k = KitMap {
        name: map_name(d, path),
        path: path.to_path_buf(),
        kind: KitKind::Csv,
        rows: Vec::new(),
        warnings: Vec::new(),
    };
    for line in lines {
        let f: Vec<&str> = line.split([',', ';']).map(str::trim).collect();
        let get = |c: Option<usize>| c.and_then(|c| f.get(c).copied()).unwrap_or("");
        let Ok(key) = get(Some(cm)).parse::<u8>() else {
            continue;
        };
        if key > 127 {
            continue;
        }
        let raw = get(Some(ci)).trim_matches('"');
        let ins = norm(raw);
        let ver_raw = get(cv).trim_matches('"');
        let ver = norm(ver_raw);
        // A piece by its name and version (or its id), else an
        // articulation by its name (Closed, Bow) in a piece of that
        // version. A map without a version column takes any version when
        // only one piece has that name.
        let in_group = |p: &Piece| {
            head_group.is_none_or(|g| std::ptr::eq(group_kind(&p.group), group_kind(g)))
        };
        let named = |p: &Piece| {
            (norm(&p.name) == ins
                && (norm(&p.variant) == ver || (cv.is_none() && p.variant.is_empty())))
                || norm(&p.id) == ins
        };
        let by_piece = d
            .pieces
            .iter()
            .position(|p| named(p) && in_group(p))
            .or_else(|| d.pieces.iter().position(named))
            .or_else(|| {
                let any: Vec<usize> = (0..d.pieces.len())
                    .filter(|&i| cv.is_none() && norm(&d.pieces[i].name) == ins)
                    .collect();
                (any.len() == 1).then(|| any[0])
            });
        let mut found = match by_piece {
            Some(pi) => Some((pi, 0)),
            None => d.pieces.iter().enumerate().find_map(|(pi, p)| {
                if norm(&p.variant) != ver {
                    return None;
                }
                p.arts
                    .iter()
                    .position(|a| norm(&a.name) == ins)
                    .map(|ai| (pi, ai))
            }),
        };
        // v1.1: the name read as a file name ("Rust14_Closed",
        // "KICK_01_BlackMass"), the version column as its folder
        // ("Hats", "RAW") or variant.
        if found.is_none() {
            found = csv_by_name(d, raw, ver_raw);
        }
        match found {
            Some((pi, ai)) => {
                let layers = get(cl).parse().ok();
                let takes = get(cr).parse().ok();
                let a = &d.pieces[pi].arts[ai];
                if layers.is_some_and(|l| l != a.layers.len()) {
                    k.warnings.push(format!(
                        "{} key {key}: the map says {} layers, the files {}",
                        k.name,
                        layers.unwrap_or(0),
                        a.layers.len()
                    ));
                }
                let have = a.layers.iter().map(|l| l.1).max().unwrap_or(0);
                if takes.is_some_and(|t| t != have) {
                    k.warnings.push(format!(
                        "{} key {key}: the map says {} round robins, the files {have}",
                        k.name,
                        takes.unwrap_or(0)
                    ));
                }
                let mut mics = Vec::new();
                for m in get(ca)
                    .split(['+', '|', ' '])
                    .filter(|m| !m.trim().is_empty())
                {
                    match d
                        .mics
                        .iter()
                        .position(|x| x.folder.eq_ignore_ascii_case(m.trim().trim_matches('"')))
                    {
                        Some(mi) if d.pieces[pi].mics.iter().any(|x| x.mic == mi) => {
                            mics.push((mi, MIC_DB))
                        }
                        Some(_) => k.warnings.push(format!(
                            "{} key {key}: {} has no {m} hits",
                            k.name, d.pieces[pi].label
                        )),
                        None => k
                            .warnings
                            .push(format!("{} key {key}: no mic folder {m}", k.name)),
                    }
                }
                if let Some(r) = k.rows.iter_mut().find(|r| r.key == key) {
                    // v1.1: a row per key and mic layer (`35,Rotten24,KICK,`
                    // then `35,Rotten24,KICK,RoomOnly`): one key, its mics.
                    if r.piece == pi && r.art == ai {
                        for m in mics {
                            if !r.mics.iter().any(|x| x.0 == m.0) {
                                r.mics.push(m);
                            }
                        }
                    } else {
                        k.warnings
                            .push(format!("{} key {key}: the key is there twice", k.name));
                    }
                    continue;
                }
                k.rows.push(KitRow {
                    key,
                    piece: pi,
                    art: ai,
                    layers,
                    takes,
                    mics,
                    pad: false,
                });
            }
            None => k.warnings.push(format!(
                "{} key {key}: no piece \"{}\" {}",
                k.name,
                get(Some(ci)),
                get(cv)
            )),
        }
    }
    k.rows.sort_by_key(|r| r.key);
    (!k.rows.is_empty()).then_some(k)
}

/// A CSV row's name read as a file name, with its version column as the
/// folder or variant it is in.
fn csv_by_name(d: &DrumPack, raw: &str, ver: &str) -> Option<(usize, usize)> {
    let hint = (!ver.is_empty() && is_drum_group(ver)).then(|| group_kind(ver).name);
    let (n, own) = parse_core(raw, hint)?;
    let want_group = if own || hint.is_some() {
        Some(group_kind(&n.group))
    } else {
        None
    };
    // v1.1: a Channel that is a group of the pack outside the drum table
    // (`103,Monastery,BELL`) names the group, not a character.
    let plain_group = !ver.is_empty()
        && !is_group_word(ver)
        && d.pieces.iter().any(|p| p.group.eq_ignore_ascii_case(ver));
    let ver_is_variant = !ver.is_empty() && !is_group_word(ver) && !plain_group;
    let cands: Vec<usize> = (0..d.pieces.len())
        .filter(|&i| {
            let p = &d.pieces[i];
            norm(&p.name) == norm(&n.name)
                && want_group.is_none_or(|g| std::ptr::eq(group_kind(&p.group), g))
                && (!plain_group || p.group.eq_ignore_ascii_case(ver))
                && if ver_is_variant {
                    norm(&p.variant) == norm(ver)
                } else if !n.variant.is_empty() {
                    norm(&p.variant) == norm(&n.variant)
                } else {
                    true
                }
        })
        .collect();
    // Of several characters, the one the pack would start with.
    let start = default_character(d);
    let pi = cands
        .iter()
        .copied()
        .find(|&i| start.as_deref().is_some_and(|s| d.pieces[i].variant == s))
        .or_else(|| cands.first().copied())?;
    let p = &d.pieces[pi];
    let ai = match &n.art {
        Some(a) => p.arts.iter().position(|x| x.name.eq_ignore_ascii_case(a))?,
        None => 0,
    };
    Some((pi, ai))
}

// ---------------------------------------------------------------- characters

/// Characters that sound like the drum as it is, preferred to start with.
const PLAIN_CHARACTERS: &[&str] = &[
    "NATURAL", "DRY", "RAW", "CLEAN", "DIRECT", "ORIGIN", "CLOSE", "STUDIO",
];

/// v1.1: the pack's characters (variants of its drums: RAW, GATED; WET,
/// DRY, DIRTY), the ones most drums have first.
pub fn characters(d: &DrumPack) -> Vec<String> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for p in d.pieces.iter().filter(|p| !p.variant.is_empty()) {
        match out.iter_mut().find(|x| x.0 == p.variant) {
            Some(x) => x.1 += 1,
            None => out.push((p.variant.clone(), 1)),
        }
    }
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| natural_cmp(&a.0, &b.0)));
    out.into_iter().map(|x| x.0).collect()
}

/// v1.1: the character a pack starts with: pack.toml's, else a plain one
/// (NATURAL, DRY, RAW ...), else the one most drums have.
pub fn default_character(d: &DrumPack) -> Option<String> {
    let all = characters(d);
    if let Some(c) = &d.toml.character {
        if let Some(x) = all.iter().find(|x| x.eq_ignore_ascii_case(c)) {
            return Some(x.clone());
        }
    }
    PLAIN_CHARACTERS
        .iter()
        .find_map(|w| all.iter().find(|x| x.eq_ignore_ascii_case(w)).cloned())
        .or_else(|| all.first().cloned())
}

/// v1.1: the characters drum `base` comes in.
pub fn characters_of(d: &DrumPack, base: &str) -> Vec<String> {
    d.pieces
        .iter()
        .filter(|p| p.base.eq_ignore_ascii_case(base) && !p.variant.is_empty())
        .map(|p| p.variant.clone())
        .collect()
}

/// v1.1: the piece of drum `base` in character `ch` (or its only one).
pub fn piece_in(d: &DrumPack, base: &str, ch: &str) -> Option<usize> {
    let mine: Vec<usize> = (0..d.pieces.len())
        .filter(|&i| d.pieces[i].base.eq_ignore_ascii_case(base))
        .collect();
    mine.iter()
        .copied()
        .find(|&i| d.pieces[i].variant.eq_ignore_ascii_case(ch))
        .or_else(|| (mine.len() == 1).then(|| mine[0]))
}

/// v1.1: kit `kit` with every drum in character `ch` where it has one
/// (the others stay as they are).
pub fn with_character(d: &DrumPack, kit: &KitMap, ch: &str) -> KitMap {
    let mut k = kit.clone();
    for r in k.rows.iter_mut() {
        let p = &d.pieces[r.piece];
        if p.variant.eq_ignore_ascii_case(ch) {
            continue;
        }
        let Some(q) = (0..d.pieces.len()).find(|&i| {
            d.pieces[i].base.eq_ignore_ascii_case(&p.base)
                && d.pieces[i].variant.eq_ignore_ascii_case(ch)
        }) else {
            continue;
        };
        let art = &p.arts[r.art].name;
        let Some(a) = d.pieces[q]
            .arts
            .iter()
            .position(|x| x.name.eq_ignore_ascii_case(art))
            .or_else(|| (d.pieces[q].arts.len() == 1).then_some(0))
        else {
            continue;
        };
        r.piece = q;
        r.art = a;
        r.mics
            .retain(|m| d.pieces[q].mics.iter().any(|x| x.mic == m.0));
    }
    k
}

/// v1.1: the kits to offer, one per name: a CSV and an SFZ with the same
/// name are one kit (the one with more keys, the SFZ when even).
pub fn kit_choices(d: &DrumPack) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for (i, k) in d.kits.iter().enumerate() {
        match out.iter().position(|&j| d.kits[j].name == k.name) {
            Some(at) => {
                let j = out[at];
                let better = k.rows.len() > d.kits[j].rows.len()
                    || (k.rows.len() == d.kits[j].rows.len() && k.kind == KitKind::Sfz);
                if better {
                    out[at] = i;
                }
            }
            None => out.push(i),
        }
    }
    out
}

// ---------------------------------------------------------------- AUTO KIT

/// Toms high to low by their names: an order number, a size (Tom10 is
/// higher than Tom16), words (high, mid, low, floor).
fn tom_height(p: &Piece) -> (u32, u32, u32) {
    let n = norm(&p.name);
    let word = if n.contains("high") {
        0
    } else if n.contains("uppermid") || n.contains("upper") {
        1
    } else if n.contains("lowermid") || n.contains("lower") {
        3
    } else if n.contains("mid") {
        2
    } else if n.contains("greatfloor") {
        7
    } else if n.contains("floor") {
        6
    } else if n.contains("low") {
        4
    } else {
        5
    };
    let size: u32 = n
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .unwrap_or(0);
    (p.order.unwrap_or(0), word, size)
}

/// The keys of `n` toms, high to low (General MIDI).
pub fn tom_keys(n: usize) -> &'static [u8] {
    match n {
        0 => &[],
        1 => &[45],
        2 => &[48, 43],
        3 => &[48, 45, 43],
        4 => &[48, 45, 43, 41],
        5 => &[50, 48, 45, 43, 41],
        _ => &[50, 48, 47, 45, 43, 41],
    }
}

/// An AUX/PERC sound's General MIDI key by its name.
fn perc_key(name: &str) -> Option<u8> {
    let n = norm(name);
    let has = |w: &[&str]| w.iter().any(|x| n.contains(x));
    Some(
        if has(&["sidestick", "crossstick", "rim", "stick"]) && !n.contains("rimshot") {
            37
        } else if has(&["clap"]) {
            39
        } else if has(&["tambourine", "tamb"]) {
            54
        } else if has(&["cowbell"]) {
            56
        } else if has(&["shaker", "maraca"]) {
            70
        } else if has(&["ghost"]) {
            // A ghost snare stroke goes next to the snare (as PERMAFROST's 39).
            39
        } else {
            return None;
        },
    )
}

/// v1.1: a kit from the names, for a pack without kit maps: one drum of
/// each kind on its General MIDI key (in the pack's starting character),
/// the other articulations in the block from 60, the rest of the sounds
/// on extra pads from 75 (from 36 when the pack has no drums). A file name's own note wins.
/// v1.1: the block of keys for the articulations that have no General
/// MIDI key (snare rim 60, edge 61, flam 62, roll 63; hi-hat TightClosed
/// 64, HalfClosed 65, HalfOpen 66, FootSplash 67, Shank 68; ride choke
/// 69; cymbal choke 70, bow 71, bell 72; tom rim 73; ride crash 74). The GM core
/// (35..59) keeps only GM sounds; extra pads of an AUTO KIT come after.
pub const EXTRA_KEYS_FROM: u8 = 60;
pub const EXTRA_KEYS_TO: u8 = 74;

/// The table's key of articulation `ai` of a piece (its group's).
fn art_key(p: &Piece, ai: usize) -> Option<u8> {
    let a = p.arts.get(ai)?;
    let g = group_kind(&p.group);
    g.arts
        .iter()
        .find(|k| k.name == a.name)
        // One sound per piece (`HAT_02_HalfOpen`): its name.
        .or_else(|| {
            let n = norm(&p.name);
            g.arts.iter().find(|k| k.words.iter().any(|w| *w == n))
        })
        .map(|k| k.key)
}

pub fn auto_kit(d: &DrumPack) -> Option<KitMap> {
    if d.pieces.is_empty() {
        return None;
    }
    let ch = default_character(d).unwrap_or_default();
    // One piece per drum: the starting character's.
    let mut bases: Vec<String> = Vec::new();
    let mut pick: Vec<usize> = Vec::new();
    for p in &d.pieces {
        if bases.iter().any(|b| b.eq_ignore_ascii_case(&p.base)) {
            continue;
        }
        bases.push(p.base.clone());
        if let Some(i) = piece_in(d, &p.base, &ch).or_else(|| {
            d.pieces
                .iter()
                .position(|q| q.base.eq_ignore_ascii_case(&p.base))
        }) {
            pick.push(i);
        }
    }
    let mut rows: Vec<KitRow> = Vec::new();
    let mut taken = [false; 128];
    let mut left: Vec<(usize, usize)> = Vec::new();
    let mics = |pi: usize| -> Vec<(usize, f32)> {
        d.pieces[pi]
            .mics
            .iter()
            .filter(|m| m.on)
            .map(|m| (m.mic, m.db))
            .collect()
    };
    let put = |key: u8,
               pi: usize,
               ai: usize,
               pad: bool,
               rows: &mut Vec<KitRow>,
               taken: &mut [bool; 128]|
     -> bool {
        if taken[key as usize] {
            return false;
        }
        taken[key as usize] = true;
        rows.push(KitRow {
            key,
            piece: pi,
            art: ai,
            layers: None,
            takes: None,
            mics: mics(pi),
            pad,
        });
        true
    };
    // Names with their own notes first.
    for &pi in &pick {
        let p = &d.pieces[pi];
        if let Some(k) = p.note {
            if p.arts.len() == 1 && put(k, pi, 0, false, &mut rows, &mut taken) {
                continue;
            }
        }
        for ai in 0..p.arts.len() {
            left.push((pi, ai));
        }
    }
    let of = |g: &str| -> Vec<(usize, usize)> {
        left.iter()
            .copied()
            .filter(|&(pi, _)| std::ptr::eq(group_kind(&d.pieces[pi].group), group_kind(g)))
            .collect()
    };
    let mut placed: Vec<(usize, usize)> = Vec::new();
    // Kicks, snares.
    let kicks = of("KICK");
    for (i, &(pi, ai)) in kicks.iter().enumerate().take(2) {
        if put([36, 35][i], pi, ai, false, &mut rows, &mut taken) {
            placed.push((pi, ai));
        }
    }
    let snares = of("SNARE");
    let mut snare_heads = 0;
    for &(pi, ai) in &snares {
        let a = &d.pieces[pi].arts[ai];
        let key = match a.name.as_str() {
            "SideStick" => Some(37),
            "Rim" => Some(37),
            "Rimshot" => Some(40),
            "Center" | "Hit" => {
                snare_heads += 1;
                match snare_heads {
                    1 => Some(38),
                    2 => Some(40),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(k) = key {
            if put(k, pi, ai, false, &mut rows, &mut taken) {
                placed.push((pi, ai));
            }
        }
    }
    // The hi-hat: the first hat piece's articulations, or (one sound per
    // piece, `HAT_01_Closed`) the hat pieces by name.
    let hats = of("HAT");
    if let Some(&(first, _)) = hats.first() {
        let label = |pi: usize, ai: usize| -> String {
            let a = &d.pieces[pi].arts[ai].name;
            if a == "Hit" {
                d.pieces[pi].name.clone()
            } else {
                a.clone()
            }
        };
        let many = d.pieces[first].arts.len() > 1;
        let arts: Vec<(usize, usize, String)> = hats
            .iter()
            .filter(|x| !many || x.0 == first)
            .map(|&(pi, ai)| (pi, ai, norm(&label(pi, ai))))
            .collect();
        let find = |names: &[&str]| {
            names
                .iter()
                .find_map(|n| arts.iter().find(|a| a.2 == norm(n)).map(|a| (a.0, a.1)))
        };
        let wants: [(u8, &[&str]); 3] = [
            (42, &["Closed", "TightClosed", "Tight", "HalfClosed", "Hit"]),
            (44, &["Pedal", "Foot", "Chick"]),
            (46, &["Open", "HalfOpen", "Loose"]),
        ];
        for (k, names) in wants {
            if let Some(pa) = find(names) {
                if !placed.contains(&pa) && put(k, pa.0, pa.1, false, &mut rows, &mut taken) {
                    placed.push(pa);
                }
            }
        }
        // One sound per piece and none of the names: the first hat closed.
        if !many && !taken[42] {
            if let Some(&pa) = hats.iter().find(|x| !placed.contains(x)) {
                if put(42, pa.0, pa.1, false, &mut rows, &mut taken) {
                    placed.push(pa);
                }
            }
        }
    }
    // Toms, high to low.
    let mut toms: Vec<usize> = Vec::new();
    for &(pi, _) in &of("TOM") {
        if !toms.contains(&pi) {
            toms.push(pi);
        }
    }
    toms.sort_by_key(|&pi| tom_height(&d.pieces[pi]));
    let tk = tom_keys(toms.len());
    for (i, &pi) in toms.iter().enumerate() {
        if let Some(&k) = tk.get(i) {
            if put(k, pi, 0, false, &mut rows, &mut taken) {
                placed.push((pi, 0));
            }
        }
    }
    // The ride: bow, bell, edge; another ride on 59.
    let rides = of("RIDE");
    let mut ride_pieces: Vec<usize> = Vec::new();
    for &(pi, _) in &rides {
        if !ride_pieces.contains(&pi) {
            ride_pieces.push(pi);
        }
    }
    for (n, &pi) in ride_pieces.iter().enumerate() {
        let p = &d.pieces[pi];
        for (ai, a) in p.arts.iter().enumerate() {
            let k = match (n, a.name.as_str()) {
                (_, "Hit") if norm(&p.name).contains("bell") => Some(53),
                (0, "Bow" | "Hit") => Some(51),
                (0, "Bell") => Some(53),
                (0, "Edge") => Some(59),
                (1, "Bow" | "Hit") => Some(59),
                (_, "Bell") => Some(53),
                _ => None,
            };
            if let Some(k) = k {
                if put(k, pi, ai, false, &mut rows, &mut taken) {
                    placed.push((pi, ai));
                }
            }
        }
    }
    // Cymbals: crashes on 49 and 57, a china on 52, a splash on 55.
    for &(pi, ai) in &of("CYM") {
        let p = &d.pieces[pi];
        let n = norm(&format!("{}{}", p.group, p.name));
        let wants: &[u8] = if n.contains("china") || n.contains("trash") {
            &[52]
        } else if n.contains("splash") {
            &[55]
        } else if n.contains("ride") {
            if n.contains("bell") {
                &[53]
            } else {
                &[51, 59]
            }
        } else {
            &[49, 57]
        };
        for &k in wants {
            if put(k, pi, ai, false, &mut rows, &mut taken) {
                placed.push((pi, ai));
                break;
            }
        }
    }
    // Percussion by name.
    for &(pi, ai) in &of("AUX") {
        if let Some(k) = perc_key(&d.pieces[pi].name) {
            if put(k, pi, ai, false, &mut rows, &mut taken) {
                placed.push((pi, ai));
            }
        }
    }
    // The drums' other articulations (TightClosed, HalfOpen, a choke) on
    // their keys of the block from 60 (docs/DRUMPACK.md), never on a
    // General MIDI drum key.
    for &(pi, ai) in &left {
        let p = &d.pieces[pi];
        if placed.contains(&(pi, ai)) || !p.is_drum() {
            continue;
        }
        if let Some(k) = art_key(p, ai).filter(|k| (EXTRA_KEYS_FROM..=EXTRA_KEYS_TO).contains(k)) {
            if put(k, pi, ai, false, &mut rows, &mut taken) {
                placed.push((pi, ai));
            }
        }
    }
    // Everything else on the pads after the kit.
    let drums = !rows.is_empty();
    let mut next: u8 = if drums { EXTRA_KEYS_TO + 1 } else { 36 };
    if let Some(m) = rows.iter().map(|r| r.key).max() {
        if m >= next {
            next = m + 1;
        }
    }
    for &(pi, ai) in &left {
        if placed.contains(&(pi, ai)) {
            continue;
        }
        while next < 128 && taken[next as usize] {
            next += 1;
        }
        if next >= 128 {
            break;
        }
        let k = next;
        put(k, pi, ai, true, &mut rows, &mut taken);
    }
    rows.sort_by_key(|r| r.key);
    Some(KitMap {
        name: AUTO_KIT.into(),
        path: d.dir.clone(),
        kind: KitKind::Auto,
        rows,
        warnings: Vec::new(),
    })
}

/// v1.1: the pieces no kit map plays and that have no drum group (sounds
/// to assign by hand).
pub fn unassigned(d: &DrumPack) -> Vec<usize> {
    (0..d.pieces.len())
        .filter(|&i| {
            !d.kits.iter().any(|k| k.rows.iter().any(|r| r.piece == i))
                && d.pieces[i].guessed
                && !d.pieces[i].is_drum()
        })
        .collect()
}

// ---------------------------------------------------------------- the check

/// `nirudaw pack-check DIR`: what a pack holds and what is wrong with it,
/// as text. The second value is false when it cannot be played.
#[cfg(feature = "stream")]
pub fn check(dir: &Path) -> (String, bool) {
    use std::fmt::Write;
    let mut o = String::new();
    let d = match read(dir) {
        Ok(d) => d,
        Err(e) => return (format!("{}: {e}\n", dir.display()), false),
    };
    let layered = is_drum_pack(dir);
    let _ = writeln!(o, "{}  ({FORMAT})", d.name);
    let _ = writeln!(o, "{}", dir.display());
    let close = d.files.iter().filter(|f| f.mic.is_none()).count();
    let _ = writeln!(
        o,
        "{} files, {} pieces, {} kit maps{}",
        d.files.len(),
        d.pieces.len(),
        d.kits.iter().filter(|k| k.kind != KitKind::Auto).count(),
        if layered {
            "  (layered: velocity layers and round robins)"
        } else {
            "  (one sample per sound)"
        }
    );
    // Audio format: rate, bits and channels from the headers.
    let mut rates: Vec<(u32, usize)> = Vec::new();
    let mut chans: Vec<(usize, usize)> = Vec::new();
    let mut bad: Vec<String> = Vec::new();
    for f in &d.files {
        match crate::stream::header_counted(&f.path) {
            Ok(h) => {
                match rates.iter_mut().find(|x| x.0 == h.rate) {
                    Some(x) => x.1 += 1,
                    None => rates.push((h.rate, 1)),
                }
                match chans.iter_mut().find(|x| x.0 == h.channels) {
                    Some(x) => x.1 += 1,
                    None => chans.push((h.channels, 1)),
                }
            }
            Err(e) => bad.push(format!("{}: {e}", f.rel)),
        }
    }
    let list = |v: &[(String, usize)]| {
        v.iter()
            .map(|(a, n)| format!("{a} ({n})"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let r: Vec<(String, usize)> = rates.iter().map(|(a, n)| (format!("{a} Hz"), *n)).collect();
    let c: Vec<(String, usize)> = chans
        .iter()
        .map(|(a, n)| {
            (
                if *a == 1 {
                    "mono".into()
                } else {
                    format!("{a} channels")
                },
                *n,
            )
        })
        .collect();
    let _ = writeln!(o, "audio: {}; {}", list(&r), list(&c));
    let mut problems = 0;
    if rates.len() > 1 {
        problems += 1;
        let _ = writeln!(
            o,
            "WARNING: sample rates differ (one rate for the whole pack)"
        );
    }
    if chans.len() > 1 {
        problems += 1;
        let _ = writeln!(o, "WARNING: mono and stereo mixed (one for the whole pack)");
    }
    for b in &bad {
        problems += 1;
        let _ = writeln!(o, "UNREADABLE: {b}");
    }
    let chars = characters(&d);
    if !chars.is_empty() {
        let start = default_character(&d).unwrap_or_default();
        let _ = writeln!(o, "characters: {} (starts with {start})", chars.join(", "));
    }
    if !d.mics.is_empty() {
        let _ = writeln!(
            o,
            "mic layers: {}",
            d.mics
                .iter()
                .map(|m| {
                    let n = d
                        .files
                        .iter()
                        .filter(|f| f.mic.is_some_and(|x| d.mics[x] == *m))
                        .count();
                    format!("{} ({}/, {n} hits)", m.name, m.folder)
                })
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    let _ = writeln!(o, "close hits: {close}");
    // Kits first: what a user picks.
    let _ = writeln!(o);
    let _ = writeln!(o, "KITS");
    for i in kit_choices(&d) {
        let k = &d.kits[i];
        let twin = d.kits.iter().any(|x| x.name == k.name && x.kind != k.kind);
        let drums = k.rows.iter().filter(|r| !r.pad).count();
        let pads = k.rows.len() - drums;
        let with_mics = k.rows.iter().filter(|r| !r.mics.is_empty()).count();
        let what = match k.kind {
            KitKind::Csv | KitKind::Sfz if twin => "sfz + csv",
            KitKind::Csv => "csv",
            KitKind::Sfz => "sfz",
            KitKind::Auto => "from the names",
        };
        let mut line = format!("  {} ({what}): {drums} keys", k.name);
        if pads > 0 {
            let first = k.rows.iter().find(|r| r.pad).map(|r| r.key).unwrap_or(0);
            let _ = write!(line, ", {pads} extra pads from key {first}");
        }
        if with_mics > 0 {
            let mut used: Vec<String> = Vec::new();
            for r in &k.rows {
                for (m, db) in &r.mics {
                    let s = format!("{} {db:+.0} dB", d.mics[*m].name);
                    if !used.contains(&s) {
                        used.push(s);
                    }
                }
            }
            let _ = write!(line, ", {with_mics} with mic layers ({})", used.join(", "));
        }
        let _ = writeln!(o, "{line}");
        if k.kind == KitKind::Auto {
            let shown: Vec<String> = k
                .rows
                .iter()
                .filter(|r| !r.pad)
                .map(|r| {
                    let p = &d.pieces[r.piece];
                    let a = &p.arts[r.art];
                    if p.arts.len() > 1 {
                        format!("{} {} {}", r.key, p.base, a.name)
                    } else {
                        format!("{} {}", r.key, p.base)
                    }
                })
                .collect();
            if !shown.is_empty() {
                for chunk in shown.chunks(6) {
                    let _ = writeln!(o, "      {}", chunk.join(", "));
                }
            }
        }
    }
    let mut map_warn = 0;
    for k in &d.kits {
        for w in &k.warnings {
            map_warn += 1;
            problems += 1;
            if map_warn <= 30 {
                let _ = writeln!(o, "      WARNING: {w}");
            }
        }
    }
    if map_warn > 30 {
        let _ = writeln!(o, "      ... and {} more map warnings", map_warn - 30);
    }
    // Pieces: one line per drum (its characters on it).
    let _ = writeln!(o);
    let _ = writeln!(o, "PIECES");
    let mut seen: Vec<String> = Vec::new();
    for p in &d.pieces {
        if seen.iter().any(|b| b.eq_ignore_ascii_case(&p.base)) {
            continue;
        }
        seen.push(p.base.clone());
        let vars = characters_of(&d, &p.base);
        let id = if vars.len() > 1 {
            p.base.clone()
        } else {
            p.id.clone()
        };
        let mut line = format!(
            "  {:<28} {:<8} {} files, {} layers, {} rr, keys: {}",
            id,
            p.role,
            p.files(),
            p.layers(),
            p.takes(),
            p.key_text()
        );
        if vars.len() > 1 {
            let _ = write!(line, "; characters {}", vars.join(" "));
        }
        if !p.mics.is_empty() {
            let _ = write!(
                line,
                "; mics {}",
                p.mics
                    .iter()
                    .map(|m| d.mics[m.mic].name.clone())
                    .collect::<Vec<_>>()
                    .join(" ")
            );
        }
        if p.guessed {
            let _ = write!(
                line,
                "; group {} {}",
                p.group,
                if p.note.is_some() {
                    "from the key in its name"
                } else if d.kits.iter().any(|k| k.kind != KitKind::Auto) {
                    "from a kit map or its folder"
                } else {
                    "from its folder"
                }
            );
        }
        let _ = writeln!(o, "{line}");
        if p.arts.len() > 1 {
            for a in &p.arts {
                let ranges = layer_ranges(&d, p, a);
                let _ = writeln!(
                    o,
                    "      {:<14} {} layers {}  rr {}",
                    a.name,
                    a.layers.len(),
                    ranges
                        .iter()
                        .map(|(a, b)| format!("{a}-{b}"))
                        .collect::<Vec<_>>()
                        .join(" "),
                    a.layers
                        .iter()
                        .map(|l| l.1.to_string())
                        .collect::<Vec<_>>()
                        .join("/")
                );
            }
        } else if let Some(a) = p.arts.first() {
            if a.layers.len() > 1 {
                let ranges = layer_ranges(&d, p, a);
                let _ = writeln!(
                    o,
                    "      velocity {}",
                    ranges
                        .iter()
                        .map(|(a, b)| format!("{a}-{b}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                );
            }
        }
        for (a, b) in &p.chokes {
            let _ = writeln!(o, "      choke: {} stop {}", a.join(", "), b.join(", "));
        }
        for q in d
            .pieces
            .iter()
            .filter(|q| q.base.eq_ignore_ascii_case(&p.base))
        {
            for w in &q.warnings {
                problems += 1;
                let _ = writeln!(o, "      WARNING: {w}");
            }
        }
    }
    // Groups outside the drum table (bells, drones, field recordings):
    // one line, not one per sound.
    let mut other: Vec<(String, usize)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for p in &d.pieces {
        if is_group_word(&p.group) || p.group == "PERC" || p.group == "FX" || p.group.is_empty() {
            continue;
        }
        if seen.iter().any(|b| b.eq_ignore_ascii_case(&p.base)) {
            continue;
        }
        seen.push(p.base.clone());
        match other.iter_mut().find(|(g, _)| *g == p.group) {
            Some((_, n)) => *n += 1,
            None => other.push((p.group.clone(), 1)),
        }
    }
    if !other.is_empty() {
        let _ = writeln!(o);
        let _ = writeln!(
            o,
            "OTHER SOUNDS (not drums, on extra pads; played as plain pieces)"
        );
        let mut line = String::from(" ");
        for (g, n) in &other {
            if line.len() > 70 {
                let _ = writeln!(o, "{line}");
                line = String::from(" ");
            }
            let _ = write!(line, " {g} {n},");
        }
        let _ = writeln!(o, "{}", line.trim_end_matches(','));
    }
    let loose = unassigned(&d);
    if !loose.is_empty() {
        let _ = writeln!(o);
        let _ = writeln!(
            o,
            "TO ASSIGN ({}: no drum group and no kit map key)",
            loose.len()
        );
        for i in loose.iter().take(20) {
            let _ = writeln!(o, "  {}", d.pieces[*i].id);
        }
    }
    if !d.unknown.is_empty() {
        let _ = writeln!(o);
        let _ = writeln!(o, "NAMES NOT READ ({})", d.unknown.len());
        for u in d.unknown.iter().take(20) {
            let _ = writeln!(o, "  {u}");
        }
    }
    for w in &d.warnings {
        problems += 1;
        let _ = writeln!(o, "WARNING: {w}");
    }
    let _ = writeln!(o);
    let _ = writeln!(
        o,
        "{}",
        if problems == 0 {
            "OK".to_string()
        } else {
            format!("{problems} warnings")
        }
    );
    (o, true)
}

// ---------------------------------------------------------------- sample root

/// v1.1: where drum packs live: `NIRU_SAMPLE_ROOT` when set (tests,
/// other machines), else `~/Music/Drum-machines/NIRU Drum Samples`
/// (`nirux samples sync` fills it).
pub fn sample_root() -> PathBuf {
    if let Some(r) = std::env::var_os("NIRU_SAMPLE_ROOT").filter(|r| !r.is_empty()) {
        return PathBuf::from(r);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join("Music/Drum-machines/NIRU Drum Samples")
}

/// v1.1: a pack as a project keeps it: its path relative to the sample
/// root when it is in there (`NIRU-DS-PERMAFROST`, or
/// `Extra/NIRU-DS-X`), else as it is.
pub fn pack_ref(dir: &Path) -> String {
    let root = sample_root();
    let rel: Option<PathBuf> = dir
        .strip_prefix(&root)
        .ok()
        .map(Path::to_path_buf)
        .or_else(|| {
            let (a, b) = (dir.canonicalize().ok()?, root.canonicalize().ok()?);
            a.strip_prefix(&b).ok().map(Path::to_path_buf)
        })
        .filter(|r| !r.as_os_str().is_empty());
    match rel {
        Some(r) => r.to_string_lossy().into_owned(),
        None => dir.to_string_lossy().into_owned(),
    }
}

/// v1.1: the folder of a pack reference (`pack_ref`): an absolute path
/// as it is, a relative one in the sample root (else next to `base`, a
/// project folder, for kits kept in a project). Err names the pack and
/// how to get it when it is not on this machine.
pub fn resolve_pack(r: &str, base: Option<&Path>) -> Result<PathBuf, String> {
    let p = PathBuf::from(r);
    let tries: Vec<PathBuf> = if p.is_absolute() {
        vec![p.clone()]
    } else {
        let mut v = vec![sample_root().join(&p)];
        if let Some(b) = base {
            v.push(b.join(&p));
        }
        v
    };
    tries
        .into_iter()
        .find(|t| t.exists())
        .ok_or_else(|| missing_pack_text(r))
}

/// The text for a pack that is not here (NIRUDRUMS' dialog, NIRUDAW).
pub fn missing_pack_text(r: &str) -> String {
    let name = Path::new(r)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| r.to_string());
    format!(
        "The drum pack {name} is not on this computer. Run: nirux samples sync (it gets the packs), then open the project again (it looks in {}).",
        sample_root().display()
    )
}
