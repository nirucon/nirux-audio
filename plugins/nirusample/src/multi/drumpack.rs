//! NIRU-DS layered drum packs (format v1, `docs/DRUMPACK.md`): a folder of
//! drum hits named `<GROUP>_<Name>[_<Variant>]_v<LAYER>_rr<TAKE>.wav`
//! becomes pieces (one drum each: a kick, a snare in one treatment, the
//! hi-hat with all its articulations, the ride with bow, bell and edge),
//! each with its velocity layers and round robins, played by NIRUSAMPLE
//! as one sound on one channel.
//!
//! Nothing here knows a particular pack: groups, articulations and roles
//! come from the names through the keyword table (`GROUPS`), the layer
//! ranges are split evenly unless a kit SFZ or `pack.toml` says
//! otherwise, and kit maps (`*.csv` with `MIDI,Instrument,Version,
//! Layers,RR`, `*.sfz`) in the top folder are found by themselves.
//! Unknown groups and names load as plain layered pieces.
//!
//! A piece is chosen by its id (`KICK_BlackEarth`, `SNARE_FrozenLake_RAW`,
//! `HAT`) in the `piece` text slot, or as keys of a kit SFZ
//! (`sfz:FROST.sfz:42,44,46`), which plays those regions exactly as the
//! SFZ has them (NIRUDAW's KIT TO TRACKS). `piece_map` can give the keys
//! each articulation plays (`Closed=42,Open=46+47`, `=36` for a piece
//! with one articulation).
use super::pack::{self, ArtDesc, PackDesc, PackToml, ZoneDesc, ZoneLoop};
use std::path::{Path, PathBuf};

/// The format this module reads.
pub const FORMAT: &str = "NIRU-DS layered drum pack v1";

/// The longest choke fade (seconds) and the default.
pub const CHOKE_S: f32 = 0.03;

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
        words: &["kick", "kicks", "bd", "bassdrum", "kickdrum"],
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
            art("Rim", &["rim", "rimclick"], 39, None, HatRole::None),
            art("Rimshot", &["rimshot"], 40, None, HatRole::None),
            art("Edge", &["edge", "offcenter"], 41, None, HatRole::None),
            art("Flam", &["flam"], 43, None, HatRole::None),
            art("Roll", &["roll", "buzz", "press"], 45, None, HatRole::None),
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
                41,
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
                43,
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
            art("HalfOpen", &["halfopen", "semiopen"], 45, Some(0.6), Rings),
            art(
                "Open",
                &["open", "openhat", "fullopen"],
                46,
                Some(1.0),
                Rings,
            ),
            art("FootSplash", &["footsplash", "splash"], 47, None, Rings),
            art("Shank", &["shank", "closedshank", "edge"], 48, None, Closes),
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
            art(
                "Edge",
                &["edge", "crash", "shoulder"],
                59,
                None,
                HatRole::None,
            ),
            art("Choke", &["choke", "grab", "stop"], 50, None, HatRole::None),
        ],
        cymbal: true,
    },
    GroupKind {
        name: "CYM",
        words: &[
            "cym", "cyms", "cymbal", "cymbals", "crash", "crashes", "china", "splash", "stack",
            "fx",
        ],
        role: "cymbals",
        key: 49,
        arts: &[
            art("Crash", &["crash", "edge", "hit"], 49, None, HatRole::None),
            art("Bow", &["bow"], 51, None, HatRole::None),
            art("Bell", &["bell", "cup"], 53, None, HatRole::None),
            art(
                "Choke",
                &["choke", "grab", "stop", "choked"],
                50,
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
                60,
                None,
                HatRole::None,
            ),
            art("Rim", &["rim", "rimshot"], 61, None, HatRole::None),
        ],
        cymbal: false,
    },
    GroupKind {
        name: "AUX",
        words: &["aux", "perc", "percussion", "fxperc"],
        role: "perc",
        key: 60,
        arts: &[],
        cymbal: false,
    },
];

/// A plain group (PERC, FX and anything unknown): one key, no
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

/// The table entry of a group name ("HAT", "HiHat", "hh"); `PLAIN` for
/// unknown ones.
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

// ---------------------------------------------------------------- names

/// What a file name says.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct DrumName {
    /// As written (upper case of the group's first word, "HAT").
    pub group: String,
    /// The drum's own name ("FrozenLake"); empty for "HAT_Closed".
    pub name: String,
    /// A treatment or version ("RAW", "GATED"): an upper case word after
    /// the name.
    pub variant: String,
    /// The articulation, by the table's name ("Closed"), or as written
    /// when the pack.toml names it.
    pub art: Option<String>,
    /// Velocity layer (v1 softest) and round robin take; None: one.
    pub layer: Option<u32>,
    pub take: Option<u32>,
}

impl DrumName {
    /// The piece this file belongs to: `GROUP[_Name][_Variant]`.
    pub fn piece_id(&self) -> String {
        let mut s = self.group.clone();
        for p in [&self.name, &self.variant] {
            if !p.is_empty() {
                s.push('_');
                s.push_str(p);
            }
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

/// Read `<GROUP>_<Name>[_<Variant>][_<Art>]_v<N>_rr<N>` (the stem, without
/// its extension). `folder` is the group folder the file sits in (its
/// first folder below the pack), used when the name has no group of its
/// own. The layer and take may come in either order or be missing.
pub fn parse_name(stem: &str, folder: Option<&str>) -> Option<DrumName> {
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
    if toks.is_empty() {
        return None;
    }
    // The group: the name's first word when it is one (a known group, the
    // folder's name, or an upper case word with more after it), else the
    // folder.
    let first = toks[0];
    let folder_is = folder.is_some_and(|f| norm(f) == norm(first));
    let known = !std::ptr::eq(group_kind(first), &PLAIN) || norm(first) == "fx";
    let group = if known || folder_is || (is_upper_word(first) && toks.len() > 1) {
        toks.remove(0).to_string()
    } else if let Some(f) = folder {
        f.to_string()
    } else {
        "PERC".to_string()
    };
    let group_up = group.to_ascii_uppercase();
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
    // A hi-hat or ride named only by its articulation is the group's
    // own piece ("HAT_Closed"); a name that is a numbered order word
    // ("TOM_02_Mid") keeps both.
    Some(DrumName {
        group: group_up,
        name: name.join(""),
        variant: variant.join("_"),
        art,
        layer,
        take,
    })
}

// ---------------------------------------------------------------- pack.toml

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

/// The drum part of `pack.toml` (`[drums]` and `[piece.ID]`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrumToml {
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
    pub pieces: Vec<PieceToml>,
}

impl DrumToml {
    pub fn piece(&self, id: &str) -> Option<&PieceToml> {
        self.pieces.iter().find(|p| p.id.eq_ignore_ascii_case(id))
    }
}

fn parse_tops(v: &pack::Val, warn: &mut Vec<String>, what: &str) -> Vec<u8> {
    let mut out = Vec::new();
    if let pack::Val::List(l) = v {
        for x in l {
            if let pack::Val::Num(n) = x {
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

fn strings(v: &pack::Val) -> Vec<String> {
    match v {
        pack::Val::List(l) => l
            .iter()
            .filter_map(|x| match x {
                pack::Val::Str(s) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        pack::Val::Str(s) => vec![s.clone()],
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
                .or_else(|| pack::note_number(x))
                .filter(|&n| n < 128)
        })
        .collect();
    (!keys.is_empty()).then(|| (a.trim().to_string(), keys))
}

/// Read the drum part of a pack.toml (`[drums]`, `[piece.ID]`); the rest
/// of the file is `pack::parse_toml`'s.
pub fn parse_drum_toml(text: &str, warn: &mut Vec<String>) -> DrumToml {
    let mut t = DrumToml::default();
    let mut table = String::new();
    let mut pending = String::new();
    for raw in text.lines() {
        let line = pack::strip_comment(raw).trim();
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
        if table != "drums" && !table.starts_with("piece.") {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim().trim_matches('"').to_string();
        let Some(val) = pack::parse_val(v) else {
            warn.push(format!("pack.toml: cannot read the value of {k}"));
            continue;
        };
        let num = match &val {
            pack::Val::Num(n) => Some(*n),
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
}

/// Where a kit map comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitKind {
    Csv,
    Sfz,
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

/// A layered drum pack as read from its folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrumPack {
    pub dir: PathBuf,
    pub name: String,
    pub files: Vec<DrumFile>,
    pub pieces: Vec<Piece>,
    pub kits: Vec<KitMap>,
    pub toml: DrumToml,
    pub inst_toml: PackToml,
    /// Velocity ranges a kit SFZ gives files (by file index).
    pub sfz_ranges: Vec<Option<(u8, u8)>>,
    /// The SFZ's amp_veltrack (percent), when a kit SFZ has one.
    pub sfz_veltrack: Option<f32>,
    /// Audio files whose names could not be read.
    pub unknown: Vec<String>,
    pub warnings: Vec<String>,
}

fn is_audio(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| pack::AUDIO_EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)))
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

/// Audio files in the pack's folders at any depth up to `MAX_DEPTH`
/// (group folders, treatment folders, add-on folders with a folder per
/// piece), with the top folder each is in. Folders named Demo(s), Docs
/// or MIDI in the top folder are not drums.
fn walk(dir: &Path, depth: usize, group: Option<&str>, out: &mut Vec<(PathBuf, Option<String>)>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut es: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| !hidden(p))
        .collect();
    es.sort_by(|a, b| {
        niruaudio::filebrowse::natural_cmp(&a.to_string_lossy(), &b.to_string_lossy())
    });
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
                let g = if depth == 0 { Some(n.as_str()) } else { group };
                walk(&p, depth + 1, g, out);
            }
        } else if is_audio(&p) && depth > 0 {
            out.push((p, group.map(str::to_string)));
        }
    }
}

/// Whether `dir` is a layered drum pack: audio in group folders, most of
/// it with `_v<N>` or `_rr<N>` in the name, or a pack.toml with
/// `[drums]`. Old NIRU-DS packs (one sample per sound) are not.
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
    walk(dir, 0, None, &mut files);
    if files.len() < 2 {
        return false;
    }
    let marked = files
        .iter()
        .filter(|(p, _)| {
            let s = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let last = s.rsplit('_').next().unwrap_or("");
            numbered(last, "v").is_some() || numbered(last, "rr").is_some()
        })
        .count();
    marked >= 2 && marked * 2 >= files.len()
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn label_of(n: &DrumName) -> String {
    let mut s = n.group.clone();
    for p in [&n.name, &n.variant] {
        if !p.is_empty() {
            s.push(' ');
            s.push_str(&p.replace('_', " "));
        }
    }
    s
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
        d.inst_toml = pack::parse_toml(&text, &mut Vec::new());
        d.toml = parse_drum_toml(&text, &mut d.warnings);
    }
    d.name = d.inst_toml.name.clone().unwrap_or_else(|| {
        folder
            .strip_prefix("NIRU-DS-")
            .filter(|s| !s.is_empty())
            .unwrap_or(&folder)
            .to_string()
    });
    let mut found = Vec::new();
    walk(dir, 0, None, &mut found);
    for (p, g) in found {
        let rel = p
            .strip_prefix(dir)
            .unwrap_or(&p)
            .to_string_lossy()
            .into_owned();
        match parse_name(&stem(&p), g.as_deref()) {
            Some(n) => d.files.push(DrumFile { path: p, rel, n }),
            None => d.unknown.push(rel),
        }
    }
    if d.files.is_empty() {
        return Err("no drum hits found (GROUP/GROUP_Name_v1_rr1.wav)".into());
    }
    // Pieces, in the order of the table's groups, then the others.
    let mut ids: Vec<String> = Vec::new();
    for f in &d.files {
        let id = f.n.piece_id();
        if !ids.iter().any(|i| i.eq_ignore_ascii_case(&id)) {
            ids.push(id);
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
        rank(a)
            .cmp(&rank(b))
            .then_with(|| niruaudio::filebrowse::natural_cmp(a, b))
    });
    for id in ids {
        let piece = build_piece(&d, &id);
        d.pieces.push(piece);
    }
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
        da.cmp(&db).then_with(|| {
            niruaudio::filebrowse::natural_cmp(&a.to_string_lossy(), &b.to_string_lossy())
        })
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
    d.sfz_ranges = vec![None; d.files.len()];
    for p in &tops {
        let is_sfz = p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("sfz"));
        let k = if is_sfz {
            read_sfz_map(&mut d, p)
        } else {
            read_csv_map(&d, p)
        };
        if let Some(k) = k {
            d.kits.push(k);
        }
    }
    Ok(d)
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
        .filter(|&i| d.files[i].n.piece_id().eq_ignore_ascii_case(id))
        .collect();
    let n0 = d.files[files[0]].n.clone();
    let gk = group_kind(&n0.group);
    let toml = d.toml.piece(id);
    let mut p = Piece {
        id: id.to_string(),
        label: toml
            .and_then(|t| t.name.clone())
            .unwrap_or_else(|| label_of(&n0)),
        group: n0.group.clone(),
        role: toml
            .and_then(|t| t.role.clone())
            .unwrap_or_else(|| gk.role.to_string()),
        cymbal: gk.cymbal,
        ..Default::default()
    };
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
        // Gaps and uneven takes.
        if let (Some(&lo), Some(&hi)) = (layers.first(), layers.last()) {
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
    let s = niruaudio::sfz::parse(path);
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
        if !(0..128).contains(&key) || k.rows.iter().any(|x| x.key == key as u8) {
            continue;
        }
        if let Some((pi, ai)) = file_place(d, fi) {
            k.rows.push(KitRow {
                key: key as u8,
                piece: pi,
                art: ai,
                layers: None,
                takes: None,
            });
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
    let cm = col(&["midi", "key", "note", "midinote", "midikey", "notenumber"])?;
    let cv = col(&["version", "variant", "treatment", "type"]);
    let cl = col(&["layers", "velocitylayers", "vel"]);
    let cr = col(&["rr", "roundrobin", "roundrobins", "takes"]);
    let ci = col(&[
        "instrument",
        "name",
        "piece",
        "sound",
        "drum",
        "articulation",
    ])
    .or_else(|| {
        (0..head.len()).find(|&i| i != cm && Some(i) != cv && Some(i) != cl && Some(i) != cr)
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
        let f: Vec<&str> = line.split(',').map(str::trim).collect();
        let get = |c: Option<usize>| c.and_then(|c| f.get(c).copied()).unwrap_or("");
        let Ok(key) = get(Some(cm)).parse::<u8>() else {
            continue;
        };
        if key > 127 {
            continue;
        }
        let ins = norm(get(Some(ci)).trim_matches('"'));
        let ver = norm(get(cv).trim_matches('"'));
        // A piece by its name and version (or its id), else an
        // articulation by its name (Closed, Bow) in a piece of that
        // version. A map without a version column takes any version when
        // only one piece has that name.
        let in_group = |p: &Piece| {
            head_group.is_none_or(|g| {
                std::ptr::eq(
                    group_kind(&d.files[p.arts[0].files[0]].n.group),
                    group_kind(g),
                )
            })
        };
        let named = |p: &Piece| {
            let n = &d.files[p.arts[0].files[0]].n;
            (norm(&n.name) == ins
                && (norm(&n.variant) == ver || (cv.is_none() && n.variant.is_empty())))
                || norm(&p.id) == ins
        };
        let by_piece = d
            .pieces
            .iter()
            .position(|p| named(p) && in_group(p))
            .or_else(|| d.pieces.iter().position(named))
            .or_else(|| {
                let any: Vec<usize> = (0..d.pieces.len())
                    .filter(|&i| {
                        cv.is_none() && norm(&d.files[d.pieces[i].arts[0].files[0]].n.name) == ins
                    })
                    .collect();
                (any.len() == 1).then(|| any[0])
            });
        let found = match by_piece {
            Some(pi) => Some((pi, 0)),
            None => d.pieces.iter().enumerate().find_map(|(pi, p)| {
                let n = &d.files[p.arts[0].files[0]].n;
                if norm(&n.variant) != ver {
                    return None;
                }
                p.arts
                    .iter()
                    .position(|a| norm(&a.name) == ins)
                    .map(|ai| (pi, ai))
            }),
        };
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
                k.rows.push(KitRow {
                    key,
                    piece: pi,
                    art: ai,
                    layers,
                    takes,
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

// ---------------------------------------------------------------- playing

/// What a piece plays besides its zones: its articulations' keys and
/// openness, what chokes what, the pack's defaults.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrumDesc {
    pub id: String,
    pub label: String,
    pub role: String,
    pub cymbal: bool,
    /// (name, keys, openness, hat role) per articulation.
    pub arts: Vec<(String, Vec<u8>, Option<f32>, HatRole)>,
    pub crossfade: u8,
    /// Velocity amount (%), when the pack or the kit SFZ gives one.
    pub velocity: Option<f32>,
    /// Round robin by cycle (SFZ seq_position) rather than at random.
    pub cycle: bool,
    pub choke_s: f32,
}

/// The `piece_map` text: `sfz=FILE` and `Art=key+key` entries, comma
/// separated (`=36` for a piece with one articulation).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PieceMap {
    pub keys: Vec<(String, Vec<u8>)>,
}

impl PieceMap {
    pub fn parse(s: &str) -> PieceMap {
        PieceMap {
            keys: s
                .split([',', ';', '\n'])
                .filter_map(|e| parse_key_entry(e.trim()))
                .collect(),
        }
    }
    pub fn text(&self) -> String {
        self.keys
            .iter()
            .map(|(a, k)| {
                format!(
                    "{a}={}",
                    k.iter()
                        .map(|x| x.to_string())
                        .collect::<Vec<_>>()
                        .join("+")
                )
            })
            .collect::<Vec<_>>()
            .join(",")
    }
    fn get(&self, art: &str, single: bool) -> Option<&Vec<u8>> {
        self.keys
            .iter()
            .find(|(a, _)| a.eq_ignore_ascii_case(art) || (single && a.is_empty()))
            .map(|(_, k)| k)
    }
}

/// The piece `id` of pack `d` with its keys from `map` (empty: the
/// pack's own), as zones for `inst::build`.
pub fn piece_desc(d: &DrumPack, id: &str, map: &PieceMap) -> Result<(PackDesc, DrumDesc), String> {
    let p = d
        .pieces
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(id))
        .ok_or_else(|| format!("no piece {id} in {}", d.name))?;
    let mut arts = p.arts.clone();
    let single = arts.len() == 1;
    if !map.keys.is_empty() {
        for a in arts.iter_mut() {
            a.keys = map.get(&a.name, single).cloned().unwrap_or_default();
        }
        // An articulation the map does not name is not played.
        if !single {
            arts.retain(|a| !a.keys.is_empty());
        }
    }
    // Choke groups: every articulation that chokes another shares a group
    // with the others choking the same ones (SFZ has one off_by a zone).
    let idx = |n: &str| arts.iter().position(|a| a.name.eq_ignore_ascii_case(n));
    let mut group = vec![0u32; arts.len()];
    let mut off_by = vec![0u32; arts.len()];
    let mut next = 1u32;
    for (chokers, choked) in &p.chokes {
        let cs: Vec<usize> = chokers.iter().filter_map(|n| idx(n)).collect();
        let ts: Vec<usize> = choked.iter().filter_map(|n| idx(n)).collect();
        if cs.is_empty() || ts.is_empty() {
            continue;
        }
        // Join a group one of them is in already.
        let g = cs
            .iter()
            .map(|&c| group[c])
            .chain(ts.iter().map(|&t| off_by[t]))
            .find(|&g| g != 0)
            .unwrap_or_else(|| {
                next += 1;
                next - 1
            });
        for &c in &cs {
            group[c] = g;
        }
        for &t in &ts {
            off_by[t] = g;
        }
    }
    let mut zones = Vec::new();
    for (ai, a) in arts.iter().enumerate() {
        let ranges = layer_ranges(d, p, a);
        let spans: Vec<(u8, u8)> = if a.keys.is_empty() {
            vec![(0, 127)]
        } else {
            a.keys.iter().map(|&k| (k, k)).collect()
        };
        for (li, &(layer, _)) in a.layers.iter().enumerate() {
            let (lovel, hivel) = ranges.get(li).copied().unwrap_or((1, 127));
            let mut takes: Vec<usize> = a
                .files
                .iter()
                .copied()
                .filter(|&f| d.files[f].n.layer.unwrap_or(1) == layer)
                .collect();
            takes.sort_by_key(|&f| d.files[f].n.take.unwrap_or(1));
            takes.dedup_by_key(|f| d.files[*f].n.take.unwrap_or(1));
            let n = takes.len().min(255) as u8;
            for (ti, &f) in takes.iter().enumerate().take(255) {
                for &(lo, hi) in &spans {
                    let mut z = ZoneDesc::new(d.files[f].path.clone(), lo);
                    z.lokey = lo;
                    z.hikey = hi;
                    z.center = 60.0;
                    z.keytrack = 0.0;
                    z.lovel = lovel;
                    z.hivel = hivel;
                    z.seq_len = n;
                    z.seq_pos = ti as u8 + 1;
                    z.looping = ZoneLoop::OneShot;
                    z.group = group[ai];
                    z.off_by = off_by[ai];
                    zones.push(z);
                }
            }
        }
    }
    if zones.is_empty() {
        return Err(format!("{}: no articulation plays", p.label));
    }
    let toml = d.toml.piece(&p.id);
    let mut warnings = d.warnings.clone();
    warnings.extend(p.warnings.iter().cloned());
    let desc = PackDesc {
        dir: d.dir.clone(),
        name: p.label.clone(),
        format: "NIRU-DS",
        toml: PackToml {
            name: Some(p.label.clone()),
            source: d.name.clone(),
            description: format!("{} from {}", p.label, d.name),
            loop_mode: pack::LoopMode::None,
            ..d.inst_toml.clone()
        },
        arts: vec![ArtDesc {
            name: p.label.clone(),
            zones,
        }],
        modwheel: Vec::new(),
        warnings,
        drum: None,
    };
    let dd = DrumDesc {
        id: p.id.clone(),
        label: p.label.clone(),
        role: p.role.clone(),
        cymbal: p.cymbal,
        arts: arts
            .iter()
            .map(|a| (a.name.clone(), a.keys.clone(), a.open, a.hat))
            .collect(),
        crossfade: toml
            .and_then(|t| t.crossfade)
            .or(d.toml.crossfade)
            .unwrap_or(0),
        velocity: toml
            .and_then(|t| t.velocity)
            .or(d.toml.velocity)
            .or(d.sfz_veltrack),
        cycle: d.toml.round_robin.as_deref() == Some("cycle"),
        choke_s: d.toml.choke_ms.map(|m| m * 0.001).unwrap_or(CHOKE_S),
    };
    Ok((desc, dd))
}

/// A piece made of keys of an SFZ kit (`sfz:FILE:42,44,46`): those regions
/// exactly as the SFZ has them (layers, round robins in sequence, chokes,
/// gains), each on its own key. `42>46` plays the SFZ's key 42 on MIDI
/// key 46 (a drum map that is not the kit's own). NIRUDAW's KIT TO TRACKS
/// uses it so the tracks play what NIRUDRUMS played.
pub fn sfz_piece(dir: &Path, spec: &str) -> Result<(PackDesc, DrumDesc), String> {
    let rest = spec.strip_prefix("sfz:").ok_or("not an SFZ piece")?;
    let (file, keys) = rest.rsplit_once(':').unwrap_or((rest, ""));
    let path = dir.join(file);
    if !path.is_file() {
        return Err(format!("{file}: not found"));
    }
    // (the SFZ's key, the key it plays on)
    let pairs: Vec<(u8, u8)> = keys
        .split(['+', ','])
        .filter_map(|k| {
            let (a, b) = k.split_once('>').unwrap_or((k, k));
            Some((a.trim().parse::<u8>().ok()?, b.trim().parse::<u8>().ok()?))
        })
        .filter(|&(a, b)| a < 128 && b < 128)
        .collect();
    let s = niruaudio::sfz::parse(&path);
    let off = s.note_offset();
    let mut zones = Vec::new();
    let mut per_key: Vec<(u8, String)> = Vec::new();
    let mut veltrack = None;
    let mut release = 0.0f32;
    for r in &s.regions {
        let Some(sample) = r.get("sample") else {
            continue;
        };
        if sample.starts_with('*') {
            continue;
        }
        let trig = r.get("trigger").unwrap_or("attack").to_ascii_lowercase();
        if trig == "release" || trig == "release_key" {
            continue;
        }
        let (lo, hi) = match r.key("key") {
            Some(k) => (k, k),
            None => (r.key("lokey").unwrap_or(0), r.key("hikey").unwrap_or(127)),
        };
        let p = s.sample_path(sample);
        if !is_audio(&p) {
            continue;
        }
        for key in lo..=hi.min(lo + 23) {
            let k = key + off;
            if !(0..128).contains(&k) {
                continue;
            }
            let all = [(k as u8, k as u8)];
            let on: &[(u8, u8)] = if pairs.is_empty() { &all } else { &pairs };
            for &(_, k) in on.iter().filter(|x| x.0 == k as u8) {
                let mut z = ZoneDesc::new(p.clone(), k);
                z.center = 60.0;
                z.keytrack = 0.0;
                z.lovel = r.num("lovel").unwrap_or(1.0).clamp(1.0, 127.0) as u8;
                z.hivel = r.num("hivel").unwrap_or(127.0).clamp(1.0, 127.0) as u8;
                z.seq_len = r.num("seq_length").unwrap_or(1.0).clamp(1.0, 255.0) as u8;
                z.seq_pos = r.num("seq_position").unwrap_or(1.0).clamp(1.0, 255.0) as u8;
                z.gain =
                    niruaudio::dsp::db_to_gain(r.num("volume").unwrap_or(0.0).clamp(-144.0, 12.0));
                z.offset = r.num("offset").unwrap_or(0.0).max(0.0) as u64;
                z.looping = ZoneLoop::OneShot;
                z.group = r.num("group").unwrap_or(0.0).max(0.0) as u32;
                z.off_by = r.num("off_by").unwrap_or(0.0).max(0.0) as u32;
                if veltrack.is_none() {
                    veltrack = r.num("amp_veltrack");
                }
                release = release.max(r.num("ampeg_release").unwrap_or(0.0));
                if !per_key.iter().any(|x| x.0 == k) {
                    let n = parse_name(
                        &stem(&p),
                        p.parent()
                            .and_then(|x| x.file_name())
                            .and_then(|x| x.to_str()),
                    );
                    per_key.push((
                        k,
                        n.map(|n| {
                            n.piece_id() + &n.art.map(|a| format!(" {a}")).unwrap_or_default()
                        })
                        .unwrap_or_else(|| format!("Key {k}")),
                    ));
                }
                zones.push(z);
            }
        }
    }
    if zones.is_empty() {
        return Err(format!("{file}: no regions on keys {keys}"));
    }
    per_key.sort_by_key(|x| x.0);
    // The label: the files' piece ("HAT", "KICK_BlackEarth"), else the
    // kit and its keys.
    let first = &per_key[0].1;
    let base = first.split(' ').next().unwrap_or(first).to_string();
    let same = per_key
        .iter()
        .all(|x| x.1.split(' ').next() == Some(base.as_str()));
    let kit = stem(&path);
    let label = if same && !base.starts_with("Key") {
        base.replace('_', " ")
    } else {
        format!(
            "{kit} {}",
            per_key
                .iter()
                .map(|x| x.0.to_string())
                .collect::<Vec<_>>()
                .join("+")
        )
    };
    let group = base.split('_').next().unwrap_or("").to_string();
    let gk = group_kind(&group);
    let arts = per_key
        .iter()
        .map(|(k, n)| {
            let a = n.split(' ').nth(1).unwrap_or("Hit").to_string();
            let kind = art_kind(&group, &a);
            (
                if per_key.len() == 1 {
                    "Hit".to_string()
                } else {
                    a
                },
                vec![*k],
                kind.and_then(|x| x.open),
                kind.map(|x| x.hat).unwrap_or_default(),
            )
        })
        .collect();
    let desc = PackDesc {
        dir: dir.to_path_buf(),
        name: label.clone(),
        format: "NIRU-DS",
        toml: PackToml {
            name: Some(label.clone()),
            source: kit.clone(),
            description: format!("{label} from {kit}"),
            loop_mode: pack::LoopMode::None,
            ..PackToml::default()
        },
        arts: vec![ArtDesc {
            name: label.clone(),
            zones,
        }],
        modwheel: Vec::new(),
        warnings: Vec::new(),
        drum: None,
    };
    let dd = DrumDesc {
        id: spec.to_string(),
        label,
        role: gk.role.to_string(),
        cymbal: gk.cymbal,
        arts,
        crossfade: 0,
        velocity: veltrack,
        cycle: true,
        // As NIRUDRUMS: the region's release, at least 30 ms.
        choke_s: release.max(CHOKE_S),
    };
    Ok((desc, dd))
}

/// Read the piece a project names: `sfz:` keys of a kit SFZ, or a piece
/// of the layered pack in `dir`.
pub fn load_piece(dir: &Path, piece: &str, map: &str) -> Result<PackDesc, String> {
    let (mut desc, dd) = if piece.starts_with("sfz:") {
        sfz_piece(dir, piece)?
    } else {
        let d = read(dir)?;
        piece_desc(&d, piece, &PieceMap::parse(map))?
    };
    desc.drum = Some(dd);
    Ok(desc)
}

// ---------------------------------------------------------------- the check

/// `nirudaw pack-check DIR`: what a pack holds and what is wrong with it,
/// as text. The second value is false when it cannot be played.
pub fn check(dir: &Path) -> (String, bool) {
    use std::fmt::Write;
    let mut o = String::new();
    let d = match read(dir) {
        Ok(d) => d,
        Err(e) => return (format!("{}: {e}\n", dir.display()), false),
    };
    let _ = writeln!(o, "{}  ({FORMAT})", d.name);
    let _ = writeln!(o, "{}", dir.display());
    let _ = writeln!(
        o,
        "{} files, {} pieces, {} kit maps{}",
        d.files.len(),
        d.pieces.len(),
        d.kits.len(),
        if is_drum_pack(dir) {
            ""
        } else {
            "  (not detected as a layered pack: few _v/_rr names)"
        }
    );
    // Audio format: rate, bits and channels from the headers.
    let mut rates: Vec<(u32, usize)> = Vec::new();
    let mut chans: Vec<(usize, usize)> = Vec::new();
    let mut bad: Vec<String> = Vec::new();
    for f in &d.files {
        match niruaudio::stream::header_counted(&f.path) {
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
    let _ = writeln!(o);
    let _ = writeln!(o, "PIECES");
    for p in &d.pieces {
        let _ = writeln!(
            o,
            "  {:<28} {:<8} {} files, {} layers, {} rr, keys: {}",
            p.id,
            p.role,
            p.files(),
            p.layers(),
            p.takes(),
            p.key_text()
        );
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
        for (a, b) in &p.chokes {
            let _ = writeln!(o, "      choke: {} stop {}", a.join(", "), b.join(", "));
        }
        if std::ptr::eq(group_kind(&p.group), &PLAIN) && p.group != "PERC" && p.group != "FX" {
            let _ = writeln!(
                o,
                "      note: group {} is not in the table (played as a plain piece)",
                p.group
            );
        }
        for w in &p.warnings {
            problems += 1;
            let _ = writeln!(o, "      WARNING: {w}");
        }
    }
    if !d.kits.is_empty() {
        let _ = writeln!(o);
        let _ = writeln!(o, "KIT MAPS");
        for k in &d.kits {
            let _ = writeln!(
                o,
                "  {} ({}): {} keys",
                k.name,
                if k.kind == KitKind::Csv { "csv" } else { "sfz" },
                k.rows.len()
            );
            for w in &k.warnings {
                problems += 1;
                let _ = writeln!(o, "      WARNING: {w}");
            }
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
