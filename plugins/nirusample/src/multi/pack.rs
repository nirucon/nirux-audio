//! What an instrument pack holds, read from its folder without touching
//! the audio: the zones of every articulation (key range, root, velocity
//! range, round robin), loops, and the pack's own settings. Three ways,
//! in this order:
//!
//! 1. one or more `.sfz` files in the top folder (each one an
//!    articulation, used as it is);
//! 2. file names after the NIRU instrument pack format,
//!    `<NAME>_<NOTE>_v<LAYER>_rr<TAKE>.flac`, with an optional `pack.toml`;
//! 3. any folder of files with a note name in them ("Piano C4.wav").
//!
//! Subfolders with audio are articulations; `pack.toml` can make some of
//! them mod wheel crossfade layers. Keys between the sampled notes play
//! the nearest sampled note pitched (a key exactly between two plays the
//! higher one pitched down).
use std::path::{Path, PathBuf};

/// Audio files a pack plays.
pub const AUDIO_EXTS: [&str; 2] = ["wav", "flac"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoopMode {
    /// The file's loop (WAV smpl chunk) or `[loops]`, when there is one.
    #[default]
    Auto,
    /// Never loop: notes hold as long as the recording.
    None,
    /// Only the loops the files or `[loops]` give (the same as Auto).
    File,
}

/// How a zone loops.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ZoneLoop {
    /// Plays once (and holds as long as the recording).
    #[default]
    None,
    /// Plays to the end even when the key is let go (SFZ one_shot).
    OneShot,
    /// Loops until the voice has faded (SFZ loop_continuous).
    Continuous,
    /// Loops while the key is held, then plays on to the end (SFZ
    /// loop_sustain).
    Sustain,
    /// A NIRU pack's sustain: the file's loop (smpl or `[loops]`), else
    /// one found in the held part (loop = "auto"). A note let go inside
    /// the loop keeps looping while the amp envelope releases; one let go
    /// before the loop plays on into the file's own tail.
    Held,
}

/// How a held note sustains past its loop start (pack.toml `sustain`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SustainMode {
    /// The loop, crossfaded at its seam.
    #[default]
    Loop,
    /// Grains scanning slowly through the loop region (no audible loop).
    Freeze,
}

/// One sample on a key and velocity range.
#[derive(Clone, Debug, PartialEq)]
pub struct ZoneDesc {
    pub path: PathBuf,
    pub lokey: u8,
    pub hikey: u8,
    /// The key the sample sounds at (MIDI, with its fine tuning: 60.05 is
    /// five cents above middle C).
    pub center: f32,
    /// 1: pitched with the key, 0: the same pitch on every key.
    pub keytrack: f32,
    pub lovel: u8,
    pub hivel: u8,
    /// Round robin: `seq_pos` (1..) of `seq_len`; 1 of 1 without.
    pub seq_len: u8,
    pub seq_pos: u8,
    /// Linear gain.
    pub gain: f32,
    pub looping: ZoneLoop,
    /// Loop points in frames of the file (end exclusive); None: the
    /// file's own when the pack loops.
    pub loop_pts: Option<(u64, u64)>,
    /// Loop crossfade in seconds.
    pub xfade_s: f32,
    /// Where playing starts, in frames of the file.
    pub offset: u64,
    /// SFZ choke groups: a note in `group` stops zones whose `off_by` is it.
    pub group: u32,
    pub off_by: u32,
}

impl ZoneDesc {
    pub fn new(path: PathBuf, note: u8) -> ZoneDesc {
        ZoneDesc {
            path,
            lokey: note,
            hikey: note,
            center: note as f32,
            keytrack: 1.0,
            lovel: 1,
            hivel: 127,
            seq_len: 1,
            seq_pos: 1,
            gain: 1.0,
            looping: ZoneLoop::None,
            loop_pts: None,
            xfade_s: 0.0,
            offset: 0,
            group: 0,
            off_by: 0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArtDesc {
    pub name: String,
    pub zones: Vec<ZoneDesc>,
}

/// `pack.toml`.
#[derive(Clone, Debug, PartialEq)]
pub struct PackToml {
    pub name: Option<String>,
    pub source: String,
    pub description: String,
    /// The A4 the instrument was tuned to when it was sampled (Hz).
    pub tuning: f32,
    pub mono: bool,
    pub glide_ms: f32,
    pub release_ms: Option<f32>,
    pub loop_mode: LoopMode,
    /// Articulations crossfaded by the mod wheel, in order.
    pub modwheel: Vec<String>,
    /// Loop points by file (name or stem): frames, end exclusive.
    pub loops: Vec<(String, u64, u64)>,
    /// Loop crossfade for the pack's loops (ms).
    pub loop_crossfade_ms: f32,
    pub sustain: SustainMode,
    // 1.19 own instrument
    /// What SAMPLE MY INSTRUMENT made ("percussion", "pitched", "drone"),
    /// and its zones ("CENTER=C2") or notes.
    pub kind: String,
    pub zones: Vec<String>,
}

impl Default for PackToml {
    fn default() -> Self {
        PackToml {
            name: None,
            source: String::new(),
            description: String::new(),
            tuning: 440.0,
            mono: false,
            glide_ms: 0.0,
            release_ms: None,
            loop_mode: LoopMode::Auto,
            modwheel: Vec::new(),
            loops: Vec::new(),
            loop_crossfade_ms: 0.0,
            sustain: SustainMode::Loop,
            kind: String::new(),
            zones: Vec::new(),
        }
    }
}

/// A pack as read from its folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PackDesc {
    pub dir: PathBuf,
    pub name: String,
    /// "SFZ", "NIRU pack" or "Folder".
    pub format: &'static str,
    pub toml: PackToml,
    pub arts: Vec<ArtDesc>,
    /// Articulations played together, crossfaded by the mod wheel
    /// (indices into `arts`, in wheel order; empty: none).
    pub modwheel: Vec<usize>,
    pub warnings: Vec<String>,
    /// A drum piece of a layered drum pack (`drumpack`).
    pub drum: Option<super::drumpack::DrumDesc>,
}

impl PackDesc {
    /// What can be chosen: the mod wheel set (when there is one), then
    /// every other articulation. Each is (name, articulations).
    pub fn choices(&self) -> Vec<(String, Vec<usize>)> {
        let mut out = Vec::new();
        if self.modwheel.len() >= 2 {
            let names: Vec<&str> = self
                .modwheel
                .iter()
                .map(|&a| self.arts[a].name.as_str())
                .collect();
            out.push((names.join(" > "), self.modwheel.clone()));
        }
        for (i, a) in self.arts.iter().enumerate() {
            if self.modwheel.len() < 2 || !self.modwheel.contains(&i) {
                out.push((a.name.clone(), vec![i]));
            }
        }
        out
    }
}

// ---------------------------------------------------------------- names

/// The name a pack folder shows: without the "NIRU-INST-" of the zip it
/// came in ("NIRU-INST-CINDER" is CINDER).
pub fn pack_name(folder: &str) -> String {
    let t = folder.trim();
    let rest = if t.len() > 10 && t[..10].eq_ignore_ascii_case("NIRU-INST-") {
        &t[10..]
    } else {
        t
    };
    if rest.is_empty() {
        t.to_string()
    } else {
        rest.to_string()
    }
}

/// The name an articulation folder shows: a leading number ("01 Dark",
/// "2_Open", "03-Spectral") only orders them (folders sort by it).
pub fn art_name(folder: &str) -> String {
    let t = folder.trim();
    let digits = t.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 && digits < t.len() {
        let rest = t[digits..].trim_start_matches([' ', '_', '-', '.']);
        if !rest.is_empty() && rest.len() < t.len() - digits {
            return rest.to_string();
        }
    }
    t.to_string()
}

/// A note name: C C# D D# E F F# G G# A A# B (or a flat: Db, Eb, Gb, Ab,
/// Bb) and an octave, C4 = 60. Case does not matter; "-1" is octave -1.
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

/// `v3` -> 3, `rr2` -> 2 (with the given prefix, case ignored).
fn numbered(t: &str, prefix: &str) -> Option<u32> {
    let l = t.to_ascii_lowercase();
    let rest = l.strip_prefix(prefix)?;
    if rest.is_empty() || !rest.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    rest.parse().ok().filter(|&n| n >= 1)
}

/// What a file name says: its note, velocity layer and take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Named {
    pub note: u8,
    /// Velocity layer, 1 softest (None: one layer).
    pub layer: Option<u32>,
    /// Round robin take (None: one take).
    pub take: Option<u32>,
}

/// `<NAME>_<NOTE>_v<LAYER>_rr<TAKE>`: the parts are read from the end, so
/// the name itself may hold underscores.
pub fn spec_name(stem: &str) -> Option<Named> {
    let mut parts: Vec<&str> = stem.split('_').collect();
    if parts.len() < 2 {
        return None;
    }
    let mut take = None;
    let mut layer = None;
    if let Some(n) = parts.last().and_then(|t| numbered(t, "rr")) {
        take = Some(n);
        parts.pop();
    }
    if let Some(n) = parts.last().and_then(|t| numbered(t, "v")) {
        layer = Some(n);
        parts.pop();
    }
    if parts.len() < 2 {
        return None;
    }
    let note = note_number(parts.last()?)?;
    Some(Named { note, layer, take })
}

/// Dynamic marks in loose names, softest first.
const DYNAMICS: [&str; 8] = ["ppp", "pp", "p", "mp", "mf", "f", "ff", "fff"];

/// A loose name ("Piano C4 soft.wav", "pad-a#2-rr2"): the last word that
/// is a note, and `v<N>`, `rr<N>` or a dynamic mark (pp to fff) as the
/// layer when there is one.
pub fn loose_name(stem: &str) -> Option<Named> {
    let words: Vec<&str> = stem
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
        .filter(|w| !w.is_empty())
        .collect();
    // "C-1": a minus between a note letter and a digit belongs to the note.
    let mut note = None;
    for (i, w) in words.iter().enumerate() {
        if let Some(n) = note_number(w) {
            note = Some(n);
        } else if w.len() <= 2 && i + 1 < words.len() && words[i + 1] == "1" {
            let joined = format!("{w}-1");
            if stem.contains(&joined) {
                if let Some(n) = note_number(&joined) {
                    note = Some(n);
                }
            }
        }
    }
    let note = note?;
    let mut layer = None;
    let mut take = None;
    for w in &words {
        if let Some(n) = numbered(w, "rr") {
            take = Some(n);
        } else if let Some(n) = numbered(w, "v") {
            layer = Some(n);
        } else if let Some(k) = DYNAMICS.iter().position(|d| w.eq_ignore_ascii_case(d)) {
            layer = Some(k as u32 + 1);
        }
    }
    Some(Named { note, layer, take })
}

// ---------------------------------------------------------------- pack.toml

/// A value in pack.toml.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Val {
    Str(String),
    Num(f64),
    Bool(bool),
    List(Vec<Val>),
}

pub(crate) fn strip_comment(line: &str) -> &str {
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

pub(crate) fn parse_val(v: &str) -> Option<Val> {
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

/// Read pack.toml text. Unknown keys and broken lines are skipped (and
/// named in the warnings).
pub fn parse_toml(text: &str, warnings: &mut Vec<String>) -> PackToml {
    let mut t = PackToml::default();
    let mut table = String::new();
    // A key may be continued over lines inside [ ].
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
            warnings.push(format!("pack.toml: cannot read \"{}\"", line.trim()));
            continue;
        };
        let k = k.trim().trim_matches('"').to_string();
        let Some(val) = parse_val(v) else {
            warnings.push(format!("pack.toml: cannot read the value of {k}"));
            continue;
        };
        let num = |v: &Val| match v {
            Val::Num(n) => Some(*n),
            _ => None,
        };
        if table == "loops" {
            if let Val::List(l) = &val {
                if let (Some(a), Some(b)) = (l.first().and_then(num), l.get(1).and_then(num)) {
                    if b > a && a >= 0.0 {
                        t.loops.push((k, a as u64, b as u64));
                        continue;
                    }
                }
            }
            warnings.push(format!("pack.toml: loop {k} needs [start, end]"));
            continue;
        }
        if !table.is_empty() {
            continue;
        }
        match (k.as_str(), &val) {
            ("name", Val::Str(s)) => t.name = Some(s.clone()).filter(|s| !s.trim().is_empty()),
            ("source", Val::Str(s)) => t.source = s.clone(),
            ("description", Val::Str(s)) => t.description = s.clone(),
            ("tuning", Val::Num(n)) if (300.0..=600.0).contains(n) => t.tuning = *n as f32,
            ("mono", Val::Bool(b)) => t.mono = *b,
            ("glide_ms", Val::Num(n)) => t.glide_ms = (*n as f32).clamp(0.0, 2000.0),
            ("release_ms", Val::Num(n)) => t.release_ms = Some((*n as f32).clamp(1.0, 30000.0)),
            ("loop_crossfade_ms", Val::Num(n)) => {
                t.loop_crossfade_ms = (*n as f32).clamp(0.0, 2000.0)
            }
            ("loop", Val::Str(s)) => {
                t.loop_mode = match s.to_ascii_lowercase().as_str() {
                    "none" => LoopMode::None,
                    "file" => LoopMode::File,
                    "auto" => LoopMode::Auto,
                    _ => {
                        warnings.push(format!("pack.toml: loop = \"{s}\" (auto, none or file)"));
                        LoopMode::Auto
                    }
                }
            }
            ("sustain", Val::Str(s)) => {
                t.sustain = match s.to_ascii_lowercase().as_str() {
                    "loop" => SustainMode::Loop,
                    "freeze" => SustainMode::Freeze,
                    _ => {
                        warnings.push(format!("pack.toml: sustain = \"{s}\" (loop or freeze)"));
                        SustainMode::Loop
                    }
                }
            }
            ("modwheel", Val::List(l)) => {
                t.modwheel = l
                    .iter()
                    .filter_map(|v| match v {
                        Val::Str(s) => Some(s.clone()),
                        _ => None,
                    })
                    .collect()
            }
            // 1.19 own instrument
            ("kind", Val::Str(s)) => t.kind = s.clone(),
            ("zones", Val::List(l)) => {
                t.zones = l
                    .iter()
                    .filter_map(|v| match v {
                        Val::Str(s) => Some(s.clone()),
                        _ => None,
                    })
                    .collect()
            }
            _ => warnings.push(format!("pack.toml: {k} is not used")),
        }
    }
    t
}

// ---------------------------------------------------------------- folders

fn is_audio(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Entries of a folder, sorted by name (natural order), hidden ones left out.
fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    !p.file_name()
                        .map(|n| n.to_string_lossy().starts_with('.'))
                        .unwrap_or(true)
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| {
        niruaudio::filebrowse::natural_cmp(&a.to_string_lossy(), &b.to_string_lossy())
    });
    v
}

/// Audio files right in `dir`.
fn audio_in(dir: &Path) -> Vec<PathBuf> {
    entries(dir)
        .into_iter()
        .filter(|p| p.is_file() && is_audio(p))
        .collect()
}

/// Whether `dir` has audio files of its own.
pub fn has_audio(dir: &Path) -> bool {
    !audio_in(dir).is_empty()
}

/// `.sfz` files right in `dir`.
pub fn sfz_in(dir: &Path) -> Vec<PathBuf> {
    entries(dir)
        .into_iter()
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("sfz"))
        })
        .collect()
}

/// Subfolders with audio in them (articulations), and the names they show.
pub fn art_dirs(dir: &Path) -> Vec<PathBuf> {
    entries(dir)
        .into_iter()
        .filter(|p| p.is_dir() && !audio_in(p).is_empty())
        .collect()
}

/// Whether a folder looks like a pack (an SFZ, a pack.toml, or audio in
/// it or in a subfolder).
pub fn is_pack(dir: &Path) -> bool {
    dir.is_dir()
        && (dir.join("pack.toml").is_file()
            || !sfz_in(dir).is_empty()
            || !audio_in(dir).is_empty()
            || !art_dirs(dir).is_empty())
}

/// Turn named files into zones: each sampled note covers the keys nearest
/// to it, its velocity layers split 1..127 evenly, its takes are round
/// robins.
fn zones_from_names(files: &[(PathBuf, Named)], toml: &PackToml) -> Vec<ZoneDesc> {
    let mut notes: Vec<u8> = files.iter().map(|(_, n)| n.note).collect();
    notes.sort_unstable();
    notes.dedup();
    if notes.is_empty() {
        return Vec::new();
    }
    // Each sampled note's key range: halfway to its neighbours (a key
    // exactly between goes to the higher note), the ends to 0 and 127.
    let range = |k: usize| -> (u8, u8) {
        let lo = if k == 0 {
            0
        } else {
            let a = notes[k - 1] as u32;
            let b = notes[k] as u32;
            // Keys a+1 ..= b: nearest b when key - a >= b - key.
            ((a + b).div_ceil(2)) as u8
        };
        let hi = if k + 1 == notes.len() {
            127
        } else {
            let a = notes[k] as u32;
            let b = notes[k + 1] as u32;
            ((a + b).div_ceil(2) - 1) as u8
        };
        (lo, hi)
    };
    // Tuning: sampled at A4 = tuning, played at A4 = 440.
    let cents = 1200.0 * (toml.tuning / 440.0).log2();
    let mut out = Vec::new();
    for (k, &note) in notes.iter().enumerate() {
        let (lo, hi) = range(k);
        let here: Vec<&(PathBuf, Named)> = files.iter().filter(|(_, n)| n.note == note).collect();
        let mut layers: Vec<u32> = here.iter().map(|(_, n)| n.layer.unwrap_or(1)).collect();
        layers.sort_unstable();
        layers.dedup();
        let nl = layers.len();
        for (li, &layer) in layers.iter().enumerate() {
            let lovel = (li * 127 / nl) as u8 + 1;
            let hivel = ((li + 1) * 127 / nl) as u8;
            let mut takes: Vec<&(PathBuf, Named)> = here
                .iter()
                .copied()
                .filter(|(_, n)| n.layer.unwrap_or(1) == layer)
                .collect();
            takes.sort_by_key(|(_, n)| n.take.unwrap_or(1));
            let len = takes.len().min(255) as u8;
            for (ti, (path, _)) in takes.iter().enumerate().take(255) {
                let mut z = ZoneDesc::new(path.clone(), note);
                z.lokey = lo;
                z.hikey = hi;
                z.center = note as f32 + cents / 100.0;
                z.lovel = lovel;
                z.hivel = hivel;
                z.seq_len = len;
                z.seq_pos = ti as u8 + 1;
                out.push(z);
            }
        }
    }
    out
}

/// The named zones of one folder: spec names first, else loose names.
/// Returns the zones and whether the spec names were used.
fn named_zones(dir: &Path, toml: &PackToml, warnings: &mut Vec<String>) -> (Vec<ZoneDesc>, bool) {
    let files = audio_in(dir);
    let spec: Vec<(PathBuf, Named)> = files
        .iter()
        .filter_map(|p| spec_name(&stem(p)).map(|n| (p.clone(), n)))
        .collect();
    let (named, is_spec) = if !spec.is_empty() && spec.len() * 2 >= files.len() {
        (spec, true)
    } else {
        (
            files
                .iter()
                .filter_map(|p| loose_name(&stem(p)).map(|n| (p.clone(), n)))
                .collect(),
            false,
        )
    };
    let left = files.len() - named.len();
    if left > 0 {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        warnings.push(format!("{left} files in {name} have no note in their name"));
    }
    (zones_from_names(&named, toml), is_spec)
}

/// SFZ regions into zones.
fn sfz_zones(path: &Path, warnings: &mut Vec<String>) -> Vec<ZoneDesc> {
    let s = niruaudio::sfz::parse(path);
    let offset = s.note_offset();
    let mut out = Vec::new();
    let mut skipped = 0;
    let mut switches = 0;
    for r in &s.regions {
        if r.get("sw_last").is_some() || r.get("sw_down").is_some() {
            switches += 1;
        }
        let Some(sample) = r.get("sample") else {
            continue;
        };
        if sample.starts_with('*') {
            skipped += 1;
            continue;
        }
        let trig = r.get("trigger").unwrap_or("attack").to_ascii_lowercase();
        if trig != "attack" && trig != "first" && trig != "legato" {
            skipped += 1;
            continue;
        }
        let p = s.sample_path(sample);
        if !is_audio(&p) {
            warnings.push(format!(
                "{}: only WAV and FLAC are read",
                p.file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default()
            ));
            continue;
        }
        let (lo, hi, center) = if let Some(k) = r.key("key") {
            (k, k, r.key("pitch_keycenter").unwrap_or(k))
        } else {
            (
                r.key("lokey").unwrap_or(0),
                r.key("hikey").unwrap_or(127),
                r.key("pitch_keycenter").unwrap_or(60),
            )
        };
        let clamp = |k: i32| (k + offset).clamp(0, 127) as u8;
        let (lo, hi) = (clamp(lo), clamp(hi));
        if lo > hi {
            continue;
        }
        let mut z = ZoneDesc::new(p, lo);
        z.lokey = lo;
        z.hikey = hi;
        // Pitch: transpose and tune move the sound, so the key that plays
        // it as recorded moves the other way.
        let shift = r.num("transpose").unwrap_or(0.0) + r.num("tune").unwrap_or(0.0) / 100.0;
        z.center = (center + offset) as f32 - shift;
        z.keytrack = (r.num("pitch_keytrack").unwrap_or(100.0) / 100.0).clamp(-12.0, 12.0);
        z.lovel = r.num("lovel").unwrap_or(1.0).clamp(1.0, 127.0) as u8;
        z.hivel = r.num("hivel").unwrap_or(127.0).clamp(1.0, 127.0) as u8;
        z.seq_len = r.num("seq_length").unwrap_or(1.0).clamp(1.0, 255.0) as u8;
        z.seq_pos = r.num("seq_position").unwrap_or(1.0).clamp(1.0, 255.0) as u8;
        z.gain = niruaudio::dsp::db_to_gain(r.num("volume").unwrap_or(0.0).clamp(-144.0, 12.0));
        z.offset = r.num("offset").unwrap_or(0.0).max(0.0) as u64;
        let ls = r.num("loop_start").or_else(|| r.num("loopstart"));
        let le = r.num("loop_end").or_else(|| r.num("loopend"));
        if let (Some(a), Some(b)) = (ls, le) {
            if b >= a && a >= 0.0 {
                // SFZ's loop end is the last frame of the loop.
                z.loop_pts = Some((a as u64, b as u64 + 1));
            }
        }
        // Loop modes: an unset one loops when the file (or loop_start and
        // loop_end) has a loop; Continuous or Sustain without a loop in
        // the end plays once (the loader decides).
        z.looping = match r.get("loop_mode").or_else(|| r.get("loopmode")) {
            Some("one_shot") => ZoneLoop::OneShot,
            Some("loop_sustain") => ZoneLoop::Sustain,
            Some("no_loop") => ZoneLoop::None,
            _ => ZoneLoop::Continuous,
        };
        z.xfade_s = r.num("loop_crossfade").unwrap_or(0.0).clamp(0.0, 10.0);
        z.group = r.num("group").unwrap_or(0.0).max(0.0) as u32;
        z.off_by = r.num("off_by").unwrap_or(0.0).max(0.0) as u32;
        out.push(z);
    }
    if skipped > 0 {
        warnings.push(format!(
            "{skipped} SFZ regions skipped (release triggers or generated sounds)"
        ));
    }
    if switches > 0 {
        warnings.push("SFZ keyswitches are not read: every region plays".into());
    }
    out
}

/// Read a pack's folder.
pub fn read(dir: &Path) -> Result<PackDesc, String> {
    if !dir.is_dir() {
        return Err(format!("{}: not a folder", dir.display()));
    }
    let mut warnings = Vec::new();
    let toml = match std::fs::read_to_string(dir.join("pack.toml")) {
        Ok(t) => parse_toml(&t, &mut warnings),
        Err(_) => PackToml::default(),
    };
    let folder_name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Pack".into());
    let mut d = PackDesc {
        dir: dir.to_path_buf(),
        name: toml.name.clone().unwrap_or_else(|| pack_name(&folder_name)),
        format: "Folder",
        toml: toml.clone(),
        ..Default::default()
    };
    let sfz = sfz_in(dir);
    if !sfz.is_empty() {
        d.format = "SFZ";
        for p in &sfz {
            let zones = sfz_zones(p, &mut warnings);
            if zones.is_empty() {
                warnings.push(format!("{}: no playable regions", stem(p)));
                continue;
            }
            d.arts.push(ArtDesc {
                name: stem(p),
                zones,
            });
        }
    } else {
        let mut any_spec = false;
        let (top, spec) = named_zones(dir, &toml, &mut warnings);
        any_spec |= spec;
        if !top.is_empty() {
            d.arts.push(ArtDesc {
                name: d.name.clone(),
                zones: top,
            });
        }
        for sub in art_dirs(dir) {
            let (zones, spec) = named_zones(&sub, &toml, &mut warnings);
            any_spec |= spec;
            if !zones.is_empty() {
                let folder = sub
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                d.arts.push(ArtDesc {
                    name: art_name(&folder),
                    zones,
                });
            }
        }
        if any_spec {
            d.format = "NIRU pack";
        }
        // The pack's loops and its loop setting.
        for a in d.arts.iter_mut() {
            for z in a.zones.iter_mut() {
                let name = z
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let st = stem(&z.path);
                if let Some((_, s, e)) = toml.loops.iter().find(|(k, _, _)| *k == name || *k == st)
                {
                    z.loop_pts = Some((*s, *e));
                }
                z.xfade_s = toml.loop_crossfade_ms * 0.001;
                // The file's own loop if any, else (auto) one found.
                z.looping = if toml.loop_mode == LoopMode::None {
                    ZoneLoop::None
                } else {
                    ZoneLoop::Held
                };
            }
        }
    }
    if d.arts.is_empty() {
        return Err("no samples with a note in their name (or an SFZ) found".into());
    }
    if toml.loop_mode == LoopMode::None {
        for z in d.arts.iter_mut().flat_map(|a| a.zones.iter_mut()) {
            z.looping = ZoneLoop::None;
            z.loop_pts = None;
        }
    }
    // The mod wheel set, by articulation name.
    for name in &toml.modwheel {
        let want = art_name(name);
        match d
            .arts
            .iter()
            .position(|a| a.name.eq_ignore_ascii_case(&want))
        {
            Some(i) if !d.modwheel.contains(&i) => d.modwheel.push(i),
            Some(_) => {}
            None => warnings.push(format!(
                "pack.toml: no articulation \"{name}\" for the mod wheel"
            )),
        }
    }
    if d.modwheel.len() < 2 {
        d.modwheel.clear();
    }
    d.warnings = warnings;
    Ok(d)
}
