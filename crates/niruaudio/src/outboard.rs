//! The outboard units of the rack packs, shared by NIRURACK (its slots)
//! and NIRURIG (1.4.1: its NAM capture slots can play them too): the
//! packs' outboard captures, the user's own `.nam` files in the rack's
//! user folder and the built-in NIRU WIRE.
//!
//! A pack is a rack pack when its `captures.toml` entries carry a
//! `category` (channel, comp-colour, tape, bus or master) and a `unit`
//! (a short id): `nirurack-outboard` (the approved forty units) and
//! `nirurack-user` (what ADD FROM TONE3000 fetched). The captures of one
//! unit are its settings. Two captures that differ only in a side mark
//! (L and R, left and right, CH1 and CH2, Chan 1 and 2, the two serial
//! numbers of a pair) are one stereo setting played as a true pair; an
//! entry may also say `side = "L"` or `"R"`. Every other capture plays
//! as linked dual mono.
//!
//! User units: every `.nam` in `~/.local/share/nirux-audio/rack/user/`,
//! a subfolder per unit (loose files are a unit each).
//!
//! A slot names its unit by id (`neve-1073lb`, `user:My Pre`) and its
//! setting by the file stem of the setting's (left) capture, so presets
//! stay valid when a pack is synced again or other units are added.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The browser's categories, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Cat {
    Channel,
    CompColour,
    Tape,
    Bus,
    Master,
    User,
}

pub const CATS: [Cat; 6] = [
    Cat::Channel,
    Cat::CompColour,
    Cat::Tape,
    Cat::Bus,
    Cat::Master,
    Cat::User,
];

impl Cat {
    pub fn parse(s: &str) -> Option<Cat> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "channel" => Cat::Channel,
            "comp-colour" | "comp-color" | "comp" => Cat::CompColour,
            "tape" => Cat::Tape,
            "bus" => Cat::Bus,
            "master" => Cat::Master,
            "user" => Cat::User,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Cat::Channel => "CHANNEL",
            Cat::CompColour => "COMP COLOUR",
            Cat::Tape => "TAPE",
            Cat::Bus => "BUS",
            Cat::Master => "MASTER",
            Cat::User => "USER",
        }
    }

    /// The id written in `captures.toml`.
    pub fn key(self) -> &'static str {
        match self {
            Cat::Channel => "channel",
            Cat::CompColour => "comp-colour",
            Cat::Tape => "tape",
            Cat::Bus => "bus",
            Cat::Master => "master",
            Cat::User => "user",
        }
    }
}

/// One setting of a unit: a capture, or a stereo pair of two.
#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    /// The stem of the (left) capture: what a slot saves.
    pub id: String,
    pub name: String,
    pub left: PathBuf,
    /// The right capture of a stereo pair.
    pub right: Option<PathBuf>,
    pub creator: String,
    pub license: String,
    pub url: String,
}

impl Setting {
    pub fn stereo(&self) -> bool {
        self.right.is_some()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    pub id: String,
    pub name: String,
    pub cat: Cat,
    /// The pack folder it comes from ("" for user units and NIRU WIRE).
    pub pack: String,
    pub settings: Vec<Setting>,
    /// A compressor: a NAM capture keeps its colour, not its dynamics.
    pub colour_only: bool,
    /// The tone's own title (the browser's detail line).
    pub title: String,
    pub builtin: bool,
}

impl Unit {
    pub fn creator(&self) -> &str {
        self.settings
            .first()
            .map(|s| s.creator.as_str())
            .unwrap_or("")
    }
    pub fn license(&self) -> &str {
        self.settings
            .first()
            .map(|s| s.license.as_str())
            .unwrap_or("")
    }
    pub fn url(&self) -> &str {
        self.settings.first().map(|s| s.url.as_str()).unwrap_or("")
    }
    pub fn stereo(&self) -> bool {
        self.settings.iter().any(Setting::stereo)
    }
    pub fn setting(&self, id: &str) -> Option<(usize, &Setting)> {
        self.settings.iter().enumerate().find(|(_, s)| s.id == id)
    }
}

/// Every unit, sorted by category and name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    pub units: Vec<Unit>,
}

impl Catalog {
    pub fn unit(&self, id: &str) -> Option<&Unit> {
        self.units.iter().find(|u| u.id == id)
    }
}

/// The licence as shown ("t3k" is TONE3000's own licence).
pub fn license_text(l: &str) -> String {
    match l.trim().to_ascii_lowercase().as_str() {
        "t3k" => "TONE3000 licence".into(),
        "cc-by" => "CC BY".into(),
        "" => String::new(),
        o => o.to_uppercase(),
    }
}

/// Display names of the approved outboard units (the pack names units by
/// a short id only). Unknown ids fall back to the tone's title.
pub const UNIT_NAMES: &[(&str, &str)] = &[
    ("neve-1073lb", "NEVE 1073LB"),
    ("neve-31102", "NEVE 31102"),
    ("api-512c", "API 512C"),
    ("ua-610b", "UA 610-B"),
    ("avalon-ad2022", "AVALON AD2022"),
    ("chandler-redd47", "CHANDLER REDD.47"),
    ("rnd-shelford", "RND SHELFORD"),
    ("ssl-4000g", "SSL 4000 G"),
    ("lomo-up27", "LOMO UP-27"),
    ("ua-4710d", "UA 4-710D"),
    ("acme-motown-di", "ACME MOTOWN DI"),
    ("apsi-559", "APSI 559 EQ"),
    ("la2a", "LA-2A"),
    ("1176-silver", "1176 SILVER FACE"),
    ("1176-cal", "1176"),
    ("cl1b", "TUBE-TECH CL 1B"),
    ("drawmer-1960", "DRAWMER 1960"),
    ("cobalt-box", "COBALT BOX"),
    ("gainlab-dictator", "GAINLAB DICTATOR"),
    ("vocal-1073-1176", "1073 + 1176 CHAIN"),
    ("studer-a807", "STUDER A807"),
    ("analog-tape", "ANALOG TAPE"),
    ("eisen", "EISEN IRON"),
    ("rnd-542", "RND 542 TAPE"),
    ("zulu-tape", "ZULU TAPE"),
    ("culture-vulture", "CULTURE VULTURE"),
    ("tascam-424", "TASCAM 424"),
    ("onkyo-cassette", "ONKYO CASSETTE"),
    ("gssl-gold", "GSSL BUS GOLD"),
    ("ssl-fusion-bus", "SSL FUSION"),
    ("rnd-5059-red", "RND 5059 SILK"),
    ("fatso", "FATSO"),
    ("dangerous-dbox", "DANGEROUS D-BOX"),
    ("neve-mb-transformer", "NEVE BUS TRANSFORMER"),
    ("neve-mb-processor", "NEVE MASTER BUS"),
    ("ssl-bigsix-fusion", "SSL BIG SIX CHAIN"),
    ("pultec-eqp1", "PULTEC EQP-1"),
    ("magic-box-eq", "MAGIC BOX EQ"),
    ("manley-mp", "MANLEY MASSIVE PASSIVE"),
    ("spl-vitalizer", "SPL VITALIZER"),
];

/// The pack a unit of `UNIT_NAMES` comes in (for "missing" notes).
pub const OUTBOARD_PACK: &str = "nirurack-outboard";
/// The pack ADD FROM TONE3000 adds to.
pub const USER_PACK: &str = "nirurack-user";

/// The pack a unit id is known to come in, for a slot whose unit is not
/// installed here.
pub fn known_pack(id: &str) -> Option<&'static str> {
    if UNIT_NAMES.iter().any(|(u, _)| *u == id) {
        Some(OUTBOARD_PACK)
    } else if id.starts_with('t')
        && id[1..]
            .split('-')
            .next()
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    {
        Some(USER_PACK)
    } else {
        None
    }
}

/// No long dashes on screen: the en and em dashes of titles become "-".
pub fn plain(s: &str) -> String {
    s.replace(['\u{2013}', '\u{2014}'], "-")
}

fn is_comp(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    // "ratio" only as a word: "saturation" is no compressor.
    let ratio = t
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w == "ratio");
    (ratio
        || [
            "compressor",
            "compression",
            "limiter",
            "buscomp",
            "1176",
            "la-2a",
        ]
        .iter()
        .any(|w| t.contains(w)))
        && !t.contains("compression off")
}

// ---- Stereo pairs and setting names ---------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    L,
    R,
}

/// The side mark of a capture title and the title without it, if it has
/// one: an L or R (or left, right) at the end, a "[L Ch.]" tag, or left
/// or right as a word ("left mic gain 8"; not "Right Unit").
pub fn side_of(title: &str) -> Option<(Side, String)> {
    let t = title.trim();
    let lower = t.to_ascii_lowercase();
    // "[L Ch.]", "[R Ch.]".
    for (tag, side) in [("[l ch.]", Side::L), ("[r ch.]", Side::R)] {
        if let Some(p) = lower.rfind(tag) {
            let rest = format!("{}{}", &t[..p], &t[p + tag.len()..]);
            return Some((side, tidy(&rest)));
        }
    }
    // A side word at the end, after a space, an underscore or a dash.
    let core = lower.trim_end_matches([')', ']', ' ']);
    for (w, side) in [
        ("left", Side::L),
        ("right", Side::R),
        ("l", Side::L),
        ("r", Side::R),
    ] {
        if let Some(head) = core.strip_suffix(w) {
            if head.ends_with([' ', '_', '-', '(']) && !head.trim().is_empty() {
                let cut = head.trim_end_matches([' ', '_', '-', '(']).len();
                return Some((side, tidy(&t[..cut])));
            }
        }
    }
    // "left" or "right" as a word inside ("API 512c - right mic gain 8").
    let words: Vec<&str> = lower.split(' ').collect();
    for (i, w) in words.iter().enumerate() {
        let side = match *w {
            "left" => Side::L,
            "right" => Side::R,
            _ => continue,
        };
        if words.get(i + 1).is_some_and(|n| n.starts_with("unit")) {
            continue;
        }
        let orig: Vec<&str> = t.split(' ').collect();
        if orig.len() != words.len() {
            break;
        }
        let rest: Vec<&str> = orig
            .iter()
            .enumerate()
            .filter(|(k, _)| *k != i)
            .map(|(_, s)| *s)
            .collect();
        return Some((side, tidy(&rest.join(" "))));
    }
    None
}

/// A numbered channel mark ("(CH1)", "Chan 2", "SN.923") and the title
/// without it (and without a "Left Unit" or "Right Unit" note): two
/// captures of one unit that differ only in it are a pair, the lower
/// number on the left.
pub fn channel_of(title: &str) -> Option<(u32, String)> {
    let lower = title.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    for pre in ["(ch", "chan ", "sn."] {
        let mut from = 0;
        while let Some(p) = lower[from..].find(pre) {
            let at = from + p;
            let start = at + pre.len();
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            let word_start = at == 0 || !bytes[at - 1].is_ascii_alphanumeric();
            if end > start && word_start {
                let n: u32 = lower[start..end].parse().ok()?;
                let mut cut_end = end;
                if pre == "(ch" && bytes.get(end) == Some(&b')') {
                    cut_end += 1;
                }
                let mut rest = format!("{}{}", &title[..at], &title[cut_end..]);
                for u in ["Left Unit ", "Right Unit ", "left unit ", "right unit "] {
                    rest = rest.replace(u, "");
                }
                return Some((n, tidy(&rest)));
            }
            from = start;
        }
    }
    None
}

/// Spaces collapsed, separators trimmed from the ends.
fn tidy(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.trim_matches(|c: char| c == ' ' || c == '-' || c == '_' || c == '[' || c == ']')
        .replace("[ ]", "")
        .replace("()", "")
        .trim()
        .to_string()
}

fn key_of(s: &str) -> String {
    s.to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// One capture before pairing.
#[derive(Clone, Debug)]
pub struct Cap {
    pub path: PathBuf,
    /// The setting part of the title (after the tone's name).
    pub name: String,
    pub creator: String,
    pub license: String,
    pub url: String,
    /// An explicit side (`side = "L"`).
    pub side: Option<Side>,
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The settings of a unit from its captures: stereo pairs joined, names
/// shortened by what they all start with.
pub fn settings_of(caps: &[Cap]) -> Vec<Setting> {
    #[derive(Clone)]
    struct Mark {
        side: Option<Side>,
        key: String,
        name: String,
    }
    // Sides by an explicit field or a mark in the name.
    let mut marks: Vec<Mark> = caps
        .iter()
        .map(|c| match (c.side, side_of(&c.name)) {
            (Some(s), found) => {
                let n = found.map(|f| f.1).unwrap_or_else(|| c.name.clone());
                Mark {
                    side: Some(s),
                    key: key_of(&n),
                    name: n,
                }
            }
            (None, Some((s, n))) => Mark {
                side: Some(s),
                key: key_of(&n),
                name: n,
            },
            (None, None) => Mark {
                side: None,
                key: String::new(),
                name: c.name.clone(),
            },
        })
        .collect();
    // Numbered channels where no side mark was found: exactly two of one
    // key make a pair.
    let numbered: Vec<Option<(u32, String)>> = caps
        .iter()
        .zip(&marks)
        .map(|(c, m)| {
            if m.side.is_some() {
                None
            } else {
                channel_of(&c.name)
            }
        })
        .collect();
    for i in 0..caps.len() {
        let Some((ni, ki)) = &numbered[i] else {
            continue;
        };
        let same: Vec<usize> = (0..caps.len())
            .filter(|&j| {
                numbered[j]
                    .as_ref()
                    .is_some_and(|(_, k)| key_of(k) == key_of(ki))
            })
            .collect();
        if same.len() != 2 {
            continue;
        }
        let other = if same[0] == i { same[1] } else { same[0] };
        let no = numbered[other].as_ref().map(|x| x.0).unwrap_or(*ni);
        if no == *ni {
            continue;
        }
        marks[i] = Mark {
            side: Some(if *ni < no { Side::L } else { Side::R }),
            key: format!("#{}", key_of(ki)),
            name: ki.clone(),
        };
    }
    // Join the pairs: exactly one left and one right of a key.
    let mut used = vec![false; caps.len()];
    let mut out: Vec<Setting> = Vec::new();
    for i in 0..caps.len() {
        if used[i] {
            continue;
        }
        let m = &marks[i];
        if m.side.is_some() {
            let group: Vec<usize> = (0..caps.len())
                .filter(|&j| !used[j] && marks[j].side.is_some() && marks[j].key == m.key)
                .collect();
            let ls: Vec<usize> = group
                .iter()
                .copied()
                .filter(|&j| marks[j].side == Some(Side::L))
                .collect();
            let rs: Vec<usize> = group
                .iter()
                .copied()
                .filter(|&j| marks[j].side == Some(Side::R))
                .collect();
            if ls.len() == 1 && rs.len() == 1 {
                let (l, r) = (ls[0], rs[0]);
                used[l] = true;
                used[r] = true;
                let c = &caps[l];
                out.push(Setting {
                    id: stem(&c.path),
                    name: pair_name(&marks[l].name),
                    left: c.path.clone(),
                    right: Some(caps[r].path.clone()),
                    creator: c.creator.clone(),
                    license: c.license.clone(),
                    url: c.url.clone(),
                });
                continue;
            }
        }
        used[i] = true;
        let c = &caps[i];
        out.push(Setting {
            id: stem(&c.path),
            name: c.name.clone(),
            left: c.path.clone(),
            right: None,
            creator: c.creator.clone(),
            license: c.license.clone(),
            url: c.url.clone(),
        });
    }
    shorten_names(&mut out);
    for s in &mut out {
        s.name = plain(&drop_notes(&s.name));
        if s.name.is_empty() {
            s.name = "Default".into();
        }
    }
    out
}

/// A pair's name: a bracketed note left at the end ("[Pultec EQP-1]",
/// what stayed of "[Right Unit Pultec EQP-1 SN.924]") goes.
fn pair_name(n: &str) -> String {
    let t = n.trim();
    if t.ends_with(']') {
        if let Some(p) = t.rfind('[') {
            let head = t[..p].trim();
            if !head.is_empty() {
                return tidy(head);
            }
        }
    }
    t.to_string()
}

/// A setting name without what only clutters it: a bracket left open at
/// the end (a title cut short: "... [Pultec EQP-1") and a web address in
/// brackets ("(dbdspaudio.com)", the creator is credited anyway).
fn drop_notes(n: &str) -> String {
    let mut t = n.trim().to_string();
    if let Some(p) = t.rfind('[') {
        if !t[p..].contains(']') && p > 0 {
            t.truncate(p);
        }
    }
    if let (Some(a), true) = (t.rfind('('), t.trim_end().ends_with(')')) {
        let inner = &t[a + 1..t.trim_end().len() - 1];
        if inner.contains('.') && !inner.contains(' ') && a > 0 {
            t.truncate(a);
        }
    }
    tidy(&t)
}

fn words_of(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2)
        .map(str::to_lowercase)
        .collect()
}

/// A setting name without the unit's own name before a " - " ("Avalon -
/// 54 dB" of the AVALON AD2022 is "54 dB"): the part before the dash
/// goes when it shares a word with the unit's name or its tone's title.
pub fn drop_unit_prefix(name: &str, unit: &[String]) -> String {
    let Some((head, rest)) = name.split_once(" - ") else {
        return name.to_string();
    };
    let rest = rest.trim();
    if rest.is_empty() || !words_of(head).iter().any(|w| unit.contains(w)) {
        return name.to_string();
    }
    rest.to_string()
}

fn sep(w: &str) -> bool {
    !w.chars().any(|c| c.is_alphanumeric())
}

/// Drop the words every name starts with ("Neve 31102 - Pre 70" and
/// "Neve 31102 - Pre 60" become "Pre 70" and "Pre 60"): the last common
/// word stays when a name would start with a number after it.
fn shorten_names(s: &mut [Setting]) {
    if s.len() < 2 {
        return;
    }
    let words: Vec<Vec<&str>> = s.iter().map(|x| x.name.split(' ').collect()).collect();
    let min = words.iter().map(Vec::len).min().unwrap_or(0);
    let mut common = 0;
    while common < min && words.iter().all(|w| w[common] == words[0][common]) {
        common += 1;
    }
    if common == 0 || common >= min {
        return;
    }
    let starts_num = words.iter().any(|w| {
        w[common]
            .trim_start_matches(['+', '-'])
            .starts_with(|c: char| c.is_ascii_digit())
    });
    let mut cut = common;
    if starts_num {
        // Keep the last word that is not a separator ("Pre 70", "Gain -5").
        while cut > 0 && sep(words[0][cut - 1]) {
            cut -= 1;
        }
        cut = cut.saturating_sub(1);
    }
    if cut == 0 {
        return;
    }
    let new: Vec<String> = words
        .iter()
        .map(|w| {
            let rest = w[cut..].join(" ");
            rest.trim_start_matches([' ', '-', '_']).to_string()
        })
        .collect();
    if new.iter().any(String::is_empty) {
        return;
    }
    for (x, n) in s.iter_mut().zip(new) {
        x.name = n;
    }
}

// ---- Scanning -------------------------------------------------------------------------

/// Where units are found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Roots {
    pub packs: Option<PathBuf>,
    pub user: Option<PathBuf>,
}

impl Roots {
    pub fn standard() -> Roots {
        let data = crate::packs::data_root();
        Roots {
            packs: data.as_ref().map(|d| d.join("packs")),
            user: data.map(|d| d.join("rack").join("user")),
        }
    }
}

/// NIRU WIRE's unit reference and its one setting (NIRURACK's `wire`
/// module holds the model; the catalog only names it).
pub const WIRE_UNIT_ID: &str = "niru-wire";
pub const WIRE_SETTING_ID: &str = "niru-wire";

/// The built-in NIRU WIRE unit (its file is written to the cache once,
/// the model loader reads files).
pub fn wire_unit() -> Unit {
    let path = wire_path();
    Unit {
        id: WIRE_UNIT_ID.into(),
        name: "NIRU WIRE".into(),
        cat: Cat::Channel,
        pack: String::new(),
        settings: vec![Setting {
            id: WIRE_SETTING_ID.into(),
            name: "Line warmth".into(),
            left: path,
            right: None,
            creator: "NIRUX (synthetic, not a capture)".into(),
            license: "MIT".into(),
            url: String::new(),
        }],
        colour_only: false,
        title: "NIRU WIRE: a gentle line amp saturation of our own".into(),
        builtin: true,
    }
}

/// The path NIRU WIRE is read from: a virtual name the model cache knows.
pub fn wire_path() -> PathBuf {
    PathBuf::from("builtin:niru-wire.nam")
}

/// Read every unit under `roots`.
pub fn scan(roots: &Roots) -> Catalog {
    let mut units: Vec<Unit> = vec![wire_unit()];
    if let Some(packs) = &roots.packs {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(packs)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .collect()
            })
            .unwrap_or_default();
        dirs.sort();
        for dir in dirs {
            let pack = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if pack.starts_with('.') || pack.ends_with(".sync") || pack.ends_with(".old") {
                continue;
            }
            scan_pack(&dir, &pack, &mut units);
        }
    }
    if let Some(user) = &roots.user {
        scan_user(user, &mut units);
    }
    units.sort_by(|a, b| {
        (a.cat, !a.builtin, a.name.to_lowercase()).cmp(&(b.cat, !b.builtin, b.name.to_lowercase()))
    });
    Catalog { units }
}

fn scan_pack(dir: &Path, pack: &str, units: &mut Vec<Unit>) {
    let entries = crate::packs::read_captures(dir);
    // (unit id) -> (category, title of the tone, unit name, captures)
    let mut order: Vec<String> = Vec::new();
    let mut found: std::collections::HashMap<String, (Cat, String, String, Vec<Cap>)> =
        std::collections::HashMap::new();
    for e in &entries {
        if !e.get("kind").is_empty() && !e.get("kind").eq_ignore_ascii_case("nam") {
            continue;
        }
        let (Some(cat), unit) = (Cat::parse(e.get("category")), e.get("unit").trim()) else {
            continue;
        };
        let file = e.get("file");
        if unit.is_empty() || file.is_empty() || file.contains("..") || file.contains('/') {
            continue;
        }
        let path = dir.join("nam").join(file);
        if !path.is_file() {
            continue; // not fetched (yet): the unit shows what is here
        }
        let title = e.get("title");
        let (tone, setting) = match title.split_once(':') {
            Some((a, b)) if !b.trim().is_empty() => (a.trim(), b.trim()),
            _ => (title.trim(), title.trim()),
        };
        let side = match e.get("side").trim().to_ascii_uppercase().as_str() {
            "L" | "LEFT" => Some(Side::L),
            "R" | "RIGHT" => Some(Side::R),
            _ => None,
        };
        let cap = Cap {
            path,
            name: plain(setting),
            creator: e.get("creator").to_string(),
            license: e.get("license").to_string(),
            url: e.get("url").to_string(),
            side,
        };
        let name = e.get("unit_name").trim().to_string();
        let slot = found.entry(unit.to_string()).or_insert_with(|| {
            order.push(unit.to_string());
            (cat, plain(tone), name, Vec::new())
        });
        slot.3.push(cap);
    }
    for id in order {
        if units.iter().any(|u| u.id == id) {
            continue; // the first pack with a unit wins
        }
        let Some((cat, tone, name, caps)) = found.remove(&id) else {
            continue;
        };
        let mut settings = settings_of(&caps);
        let name = if !name.is_empty() {
            plain(&name).to_uppercase()
        } else if let Some((_, n)) = UNIT_NAMES.iter().find(|(u, _)| *u == id) {
            n.to_string()
        } else {
            tone.to_uppercase()
        };
        let own: Vec<String> = words_of(&format!("{name} {tone}"));
        for s in &mut settings {
            s.name = drop_unit_prefix(&s.name, &own);
        }
        let colour_only =
            cat == Cat::CompColour || is_comp(&tone) || caps.iter().any(|c| is_comp(&c.name));
        units.push(Unit {
            id,
            name,
            cat,
            pack: pack.to_string(),
            settings,
            colour_only,
            title: tone,
            builtin: false,
        });
    }
}

fn nam_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("nam"))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn user_unit(id: String, name: &str, files: Vec<PathBuf>) -> Option<Unit> {
    if files.is_empty() {
        return None;
    }
    let caps: Vec<Cap> = files
        .iter()
        .map(|p| Cap {
            path: p.clone(),
            name: stem(p).replace('_', " "),
            creator: "your own file".into(),
            license: String::new(),
            url: String::new(),
            side: None,
        })
        .collect();
    let colour_only = is_comp(name) || caps.iter().any(|c| is_comp(&c.name));
    Some(Unit {
        id,
        name: plain(name).to_uppercase(),
        cat: Cat::User,
        pack: String::new(),
        settings: settings_of(&caps),
        colour_only,
        title: format!("Your own captures in rack/user/{name}"),
        builtin: false,
    })
}

fn scan_user(root: &Path, units: &mut Vec<Unit>) {
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        if p.is_dir() {
            if let Some(u) = user_unit(format!("user:{name}"), &name, nam_files(&p)) {
                units.push(u);
            }
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("nam")) {
            let s = stem(&p);
            if let Some(u) = user_unit(format!("user:{s}"), &s, vec![p.clone()]) {
                units.push(u);
            }
        }
    }
}

// ---- The shared, cached catalog ----------------------------------------------------

struct Cache {
    roots: Option<Roots>,
    stamp: Vec<(PathBuf, Option<std::time::SystemTime>)>,
    checked: Option<Instant>,
    cat: Option<Arc<Catalog>>,
    gen: u64,
}

static CACHE: Mutex<Cache> = Mutex::new(Cache {
    roots: None,
    stamp: Vec::new(),
    checked: None,
    cat: None,
    gen: 0,
});

/// Tests and pictures: read units from `roots` instead of the user's
/// folders, from the next look on.
pub fn set_roots(roots: Roots) {
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    c.roots = Some(roots);
    c.checked = None;
    c.stamp.clear();
}

fn roots_now(c: &Cache) -> Roots {
    c.roots.clone().unwrap_or_else(Roots::standard)
}

/// What says the folders changed: the modification times of the packs
/// folder, every pack and its `nam/` and `captures.toml`, the user folder
/// and its subfolders.
fn stamp(roots: &Roots) -> Vec<(PathBuf, Option<std::time::SystemTime>)> {
    let mut v = Vec::new();
    let mut add = |p: PathBuf| {
        let t = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
        v.push((p, t));
    };
    if let Some(packs) = &roots.packs {
        add(packs.clone());
        if let Ok(rd) = std::fs::read_dir(packs) {
            let mut d: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            d.sort();
            for p in d {
                add(p.join("captures.toml"));
                add(p.join("nam"));
            }
        }
    }
    if let Some(user) = &roots.user {
        add(user.clone());
        if let Ok(rd) = std::fs::read_dir(user) {
            let mut d: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            d.sort();
            for p in d {
                add(p);
            }
        }
    }
    v
}

/// How often the folders are looked at again.
const RECHECK: Duration = Duration::from_secs(2);

/// The catalog now (read again when the folders changed, looked at every
/// two seconds at most), with a generation that moves when it changes.
pub fn catalog() -> (Arc<Catalog>, u64) {
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let due = c.checked.is_none_or(|t| t.elapsed() >= RECHECK);
    if due {
        c.checked = Some(Instant::now());
        let roots = roots_now(&c);
        let s = stamp(&roots);
        if s != c.stamp || c.gen == 0 {
            c.stamp = s;
            c.cat = Some(Arc::new(scan(&roots)));
            c.gen += 1;
        }
    }
    // Scanned on the first call (it is always due), so never empty here.
    let cat = c
        .cat
        .clone()
        .unwrap_or_else(|| Arc::new(Catalog { units: Vec::new() }));
    (cat, c.gen)
}

/// Look at the folders again at the next `catalog` call.
pub fn refresh() {
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).checked = None;
}

/// A reference as saved, from a text slot: presets made in the editor
/// join a text slot to the preset's folder, so only the last part counts.
pub fn ref_of(slot_text: &str) -> String {
    let t = slot_text.trim();
    if t.contains('/') {
        t.rsplit('/').next().unwrap_or("").to_string()
    } else {
        t.to_string()
    }
}

// ---- References from other plugins (NIRURIG 1.4.1) -----------------------------------

/// What a text slot of another plugin (NIRURIG's capture slots) writes to
/// play a rack unit: `rack:<unit id>/<setting id>`.
pub const REF_PREFIX: &str = "rack:";

/// The reference of setting `setting` of unit `unit`.
pub fn unit_ref(unit: &str, setting: &str) -> String {
    format!("{REF_PREFIX}{unit}/{setting}")
}

/// The unit and setting a reference names. A preset menu that joins text
/// slots to the preset's folder makes it a path ending in it, so the part
/// from the last `rack:` after a `/` (or at the start) counts.
pub fn parse_ref(r: &str) -> Option<(&str, &str)> {
    let t = r.trim();
    let at = if t.starts_with(REF_PREFIX) {
        0
    } else {
        t.rfind(&format!("/{REF_PREFIX}"))? + 1
    };
    let (unit, setting) = t[at + REF_PREFIX.len()..].rsplit_once('/')?;
    // A user unit's id is "user:NAME" and may hold no '/'; a setting id
    // is a file stem.
    (!unit.is_empty() && !setting.is_empty() && !unit.contains("..") && !setting.contains(".."))
        .then_some((unit, setting))
}

/// Whether `r` names a rack unit.
pub fn is_ref(r: &str) -> bool {
    parse_ref(r).is_some()
}

/// The capture a reference plays (the left one of a stereo pair) in
/// catalog `cat`, or why not: the unit is not installed (and the pack it
/// comes in, when known), or it has no such setting.
pub fn ref_file(cat: &Catalog, r: &str) -> Result<PathBuf, String> {
    let (unit, setting) = parse_ref(r).ok_or_else(|| format!("not a rack unit: {r}"))?;
    let Some(u) = cat.unit(unit) else {
        return Err(match known_pack(unit) {
            Some(p) => format!("{unit} not installed: pack {p}"),
            None => format!("{unit} not installed"),
        });
    };
    let s = u
        .setting(setting)
        .map(|(_, s)| s)
        .ok_or_else(|| format!("{}: no setting {setting}", u.name))?;
    Ok(s.left.clone())
}

/// A reference's name as shown ("NEVE 1073 Line 10"); for a unit not
/// installed here, its id and setting.
pub fn ref_label(cat: &Catalog, r: &str) -> String {
    let Some((unit, setting)) = parse_ref(r) else {
        return String::new();
    };
    match cat.unit(unit) {
        Some(u) => match u.setting(setting) {
            Some((_, s)) => format!("{} {}", u.name, s.name),
            None => u.name.clone(),
        },
        None => match UNIT_NAMES.iter().find(|(u, _)| *u == unit) {
            Some((_, n)) => n.to_string(),
            None => unit.to_string(),
        },
    }
}

/// Every setting of every unit a NAM slot elsewhere can play, in the
/// catalog's order (by category and name), NIRU WIRE left out (its model
/// is NIRURACK's own): (reference, unit name, setting name, category).
pub fn refs(cat: &Catalog) -> Vec<(String, String, String, Cat)> {
    cat.units
        .iter()
        .filter(|u| !u.builtin)
        .flat_map(|u| {
            u.settings.iter().map(|s| {
                (
                    unit_ref(&u.id, &s.id),
                    u.name.clone(),
                    s.name.clone(),
                    u.cat,
                )
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_references_parse_and_survive_a_preset_folder() {
        assert_eq!(
            unit_ref("fatso", "fatso--kick-1-n64p"),
            "rack:fatso/fatso--kick-1-n64p"
        );
        assert_eq!(
            parse_ref("rack:fatso/fatso--kick-1-n64p"),
            Some(("fatso", "fatso--kick-1-n64p"))
        );
        assert_eq!(
            parse_ref("/home/u/presets/rack:user:My Pre/hot"),
            Some(("user:My Pre", "hot"))
        );
        for bad in [
            "",
            "rack:",
            "rack:x",
            "rack:/y",
            "rack:x/",
            "fatso/kick",
            "rack:../x/y",
            "/a/xrack:b/c",
        ] {
            assert_eq!(parse_ref(bad), None, "{bad}");
        }
        let cat = Catalog {
            units: vec![wire_unit()],
        };
        assert!(ref_file(&cat, "rack:niru-wire/niru-wire").is_ok());
        let e = ref_file(&cat, "rack:fatso/fatso--kick-1-n64p").unwrap_err();
        assert!(e.contains("not installed: pack nirurack-outboard"), "{e}");
        assert!(ref_file(&cat, "rack:niru-wire/nope").is_err());
        assert_eq!(
            ref_label(&cat, "rack:niru-wire/niru-wire"),
            "NIRU WIRE Line warmth"
        );
        assert_eq!(ref_label(&cat, "rack:fatso/x"), "FATSO");
        assert!(refs(&cat).is_empty(), "NIRU WIRE is NIRURACK's own");
    }
}
